use crate::client::{converse, Source};
use crate::endpoint::Endpoint;
use crate::{server, tcp};
use std::io::{Cursor, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

fn vars<'a>(set: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<PathBuf> + 'a {
    move |name| {
        set.iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| PathBuf::from(v))
    }
}

/// Short, because a Unix socket path has about 100 bytes to live in.
pub(crate) fn scratch(name: &str) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let n = N.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("clxipc-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

/// `? …` answers, `bad` fails, `two` answers with a newline in it.
fn mock(line: &str) -> Result<Option<String>, String> {
    match line {
        "? ping" => Ok(Some("pong".into())),
        "two" => Ok(Some("a\nb".into())),
        "bad" | "k f9" => Err("no such thing".into()),
        _ => Ok(None),
    }
}

fn talk<S: crate::Conn>(stream: S, input: &str) -> (bool, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let source = Source::Stream(Box::new(Cursor::new(input.to_owned())));
    let status = converse(
        stream,
        crate::client::Start::default(),
        source,
        &mut out,
        &mut err,
        "t",
    );
    (
        status == 0,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

#[test]
fn endpoint_precedence() {
    let at = |windows, set: &[(&str, &str)]| Endpoint::resolve(windows, vars(set));
    let all = [
        ("CLX_IPC", "/o/s"),
        ("XDG_RUNTIME_DIR", "/run/u"),
        ("HOME", "/h"),
    ];
    assert_eq!(at(false, &all), Some(Endpoint::at("/o/s")));
    let xdg = at(false, &all[1..]).unwrap();
    assert_eq!(xdg.path, PathBuf::from("/run/u/capslockx/clx.sock"));
    let home = at(false, &all[2..]).unwrap();
    assert_eq!(home.path, PathBuf::from("/h/.capslockx/clx.sock"));
    assert!(home.owns_dir);
    assert_eq!(at(false, &[]), None);

    let win = at(true, &[("LOCALAPPDATA", "/l"), ("HOME", "/h")]).unwrap();
    assert_eq!(win.path, PathBuf::from("/l/CapsLockX/clx-ipc"));
}

#[test]
fn endpoint_file_format() {
    assert_eq!(tcp::parse_endpoint_file("5123 abc\n"), Some((5123, "abc")));
    assert_eq!(tcp::parse_endpoint_file("99999 abc"), None);
    assert_eq!(tcp::parse_endpoint_file("garbage"), None);
}

/// One connection over the Windows transport, which runs fine here too.
fn over_tcp(name: &str, client: impl FnOnce(&Endpoint)) {
    let endpoint = Endpoint::at(scratch(name));
    let listener = tcp::Listener::bind(&endpoint).unwrap();
    let server = std::thread::spawn(move || {
        let stream = listener.accept().unwrap();
        let _ = server::session(stream, listener.token(), mock);
    });
    client(&endpoint);
    server.join().unwrap();
}

#[test]
fn tcp_with_the_token() {
    over_tcp("a", |endpoint| {
        let (ok, out, err) = talk(tcp::connect(endpoint).unwrap(), "? ping\nk a\n");
        assert_eq!((ok, out.as_str(), err.as_str()), (true, "pong\n", ""));
    });
}

#[test]
fn tcp_without_the_token_performs_nothing() {
    over_tcp("b", |endpoint| {
        let text = std::fs::read_to_string(&endpoint.path).unwrap();
        let (port, _) = tcp::parse_endpoint_file(&text).unwrap();
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.write_all(b"auth wrong\n").unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).unwrap();
        assert!(reply.starts_with("err no_permission: "), "{reply}");
    });
}

/// What clx starts can live longer than clx.
#[test]
fn another_program_does_not_keep_the_connection() {
    use crate::Conn;
    use std::process::{Command, Stdio};

    let endpoint = Endpoint::at(scratch("k"));
    let listener = tcp::Listener::bind(&endpoint).unwrap();
    let mut client = tcp::connect(&endpoint).unwrap();
    let mut server = listener.accept().unwrap();
    let copy = server.duplicate().unwrap();
    assert!(server.read(&mut [0; 99]).unwrap() > 0, "the token");
    let (program, how) = match cfg!(windows) {
        true => ("ping", &["-n", "9", "127.0.0.1"][..]),
        false => ("sleep", &["8"][..]),
    };
    let mut other = Command::new(program);
    let mut other = other.args(how).stdout(Stdio::null()).spawn().unwrap();
    drop((server, copy));
    let limit = std::time::Duration::from_secs(4);
    client.set_patience(Some(limit)).unwrap();
    let end = client.read(&mut [0]);
    other.kill().unwrap();
    other.wait().unwrap();
    assert_eq!(end.expect("the end of the connection"), 0);
}

#[test]
fn a_question_does_not_wait_for_ever() {
    use crate::run::Link;
    use std::time::Duration;

    let endpoint = Endpoint::at(scratch("p"));
    let slow = |_| {
        |line: &str| {
            std::thread::sleep(Duration::from_millis(600));
            Ok(Some(line.to_owned()))
        }
    };
    crate::serve_at(&endpoint, slow).unwrap();
    let link = || {
        let mut link = Link::new(crate::transport::connect(&endpoint).unwrap()).unwrap();
        link.patience = Some(Duration::from_millis(100));
        link
    };
    let error = link().ask(b"? tree").expect_err("no answer yet");
    assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
    assert_eq!(error.to_string(), "no answer within 100ms");
    // What is done can take its time.
    let mut acting = link();
    assert_eq!(acting.ask(b"k a").unwrap().ok(), Some(Some("k a".into())));
    acting.patience = None;
    let answer = acting.ask(b"? tree").unwrap().ok();
    assert_eq!(answer, Some(Some("? tree".into())));
}

mod prompt {
    use super::*;
    use crate::repl::{Heard, Repl};
    use crate::run::{Link, Run};
    use crate::{serve_at, transport::connect};

    /// What a person at `clx-do -i` sees: how each line ends, stdout, stderr.
    fn at_the_prompt(lines: &[&str]) -> (Vec<Heard>, String, String) {
        let endpoint = Endpoint::at(scratch("i"));
        // As clx does it: after a failure the connection is of no use any more.
        let session = |_| {
            let (mut dead, mut mode) = (false, "normal".to_owned());
            move |line: &str| {
                dead |= line == "k f9";
                if let Some(new) = line.strip_prefix("mode=") {
                    mode = new.into();
                }
                match line {
                    _ if dead => Err("no such thing".into()),
                    "? mode" => Ok(Some(mode.clone())),
                    line => mock(line),
                }
            }
        };
        serve_at(&endpoint, session).unwrap();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let link = Link::new(connect(&endpoint).unwrap()).unwrap();
        let run = Run::new(link, &mut out, &mut err, "t");
        let mut repl = Repl::new(run, || connect(&endpoint));
        let heard = lines.iter().map(|l| repl.line(l.as_bytes()).unwrap());
        let heard = heard.collect();
        drop(repl);
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (heard, text(out), text(err))
    }

    #[test]
    fn a_prompt_goes_on_after_a_mistake() {
        let lines = ["mode=human", "k f9", "clik", "", "? mode", "k a", ":quit"];
        let (heard, out, err) = at_the_prompt(&lines);
        use Heard::*;
        assert_eq!(heard, [Done, Failed, Failed, Done, Done, Done, Quit]);
        // The mode is still there on the new connection.
        assert_eq!(out, "ok\nhuman\nok\n");
        assert_eq!(
            err,
            "! no such thing\n! `clik` is no line that clx-do knows\n"
        );
    }

    #[test]
    fn a_prompt_runs_a_block_at_its_end() {
        let lines = [
            "repeat 2",
            "print \"a\"",
            "clik",
            "end",
            "repeat 2",
            ":cancel",
            "let $x = \"b\"",
            "print $x",
            ":delay",
        ];
        let (heard, out, err) = at_the_prompt(&lines);
        use Heard::*;
        assert_eq!(
            heard,
            [More, More, More, Done, More, Done, Done, Done, Failed]
        );
        assert_eq!(out, "a\na\nok\nok\nb\n");
        assert!(err.contains("the block goes on"), "{err}");
    }
}

#[cfg(unix)]
mod unix {
    use super::*;
    use crate::{serve_at, unix};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixStream;

    fn start() -> Endpoint {
        let endpoint = Endpoint::at(scratch("s"));
        serve_at(&endpoint, |_| mock).unwrap();
        endpoint
    }

    #[test]
    fn answers_print_and_errors_fail() {
        let endpoint = start();
        let (ok, out, err) = talk(unix::connect(&endpoint).unwrap(), "? ping\nk f9\n? ping\n");
        assert!(!ok);
        assert_eq!(out, "pong\n");
        assert_eq!(err, "t: line 2: no such thing\n");
    }

    #[test]
    fn one_answer_per_line_as_netcat_sees_it() {
        let mut stream = UnixStream::connect(&start().path).unwrap();
        // CRLF, a blank line, invalid UTF-8, and no final newline.
        stream.write_all(b"? ping\r\n\n\xff\nbad").unwrap();
        stream.shutdown(std::net::Shutdown::Write).unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).unwrap();
        assert_eq!(
            reply,
            "ok pong\nok\nerr bad_line: line is not UTF-8\nerr no such thing\n"
        );
    }

    #[test]
    fn a_long_script_does_not_deadlock() {
        let script = "? ping\n".repeat(200_000);
        let (ok, out, _) = talk(unix::connect(&start()).unwrap(), &script);
        assert!(ok);
        assert_eq!(out.lines().count(), 200_000);
    }

    #[test]
    fn a_server_that_dies_midway_is_a_failure() {
        let endpoint = Endpoint::at(scratch("s"));
        serve_at(&endpoint, |_| {
            |line: &str| {
                assert_ne!(line, "k f12");
                Ok(None)
            }
        })
        .unwrap();
        let (ok, _, err) = talk(unix::connect(&endpoint).unwrap(), "k a\nk f12\nk b\n");
        assert!(!ok);
        assert!(err.contains("after 1 answered"), "{err}");
    }

    #[test]
    fn an_endless_line_is_dropped() {
        let line = "x".repeat(server::MAX_LINE + 10);
        let (ok, _, _) = talk(unix::connect(&start()).unwrap(), &line);
        assert!(!ok);
    }

    #[test]
    fn the_newest_server_takes_over_and_the_socket_is_private() {
        let endpoint = start();
        serve_at(&endpoint, |_| |_: &str| Ok(Some("second".into()))).unwrap();
        let (_, out, _) = talk(unix::connect(&endpoint).unwrap(), "? ping\n");
        assert_eq!(out, "second\n");
        let mode = std::fs::metadata(&endpoint.path)
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_regular_file_is_never_replaced() {
        let endpoint = Endpoint::at(scratch("precious"));
        std::fs::write(&endpoint.path, "keep").unwrap();
        assert!(serve_at(&endpoint, |_| mock).is_err());
        assert_eq!(std::fs::read_to_string(&endpoint.path).unwrap(), "keep");
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn a_client_that_is_gone_differs_from_one_that_finished_writing() {
        let endpoint = Endpoint::at(scratch("s"));
        let (tell, told) = std::sync::mpsc::channel();
        // Never without a limit: a lost message must fail the test, not hang it.
        let next = || told.recv_timeout(std::time::Duration::from_secs(10));
        serve_at(&endpoint, move |peer| {
            let tell = tell.clone();
            move |_: &str| {
                tell.send(peer.is_gone()).unwrap();
                for _ in 0..100 {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                    if peer.is_gone() {
                        break;
                    }
                }
                tell.send(peer.is_gone()).unwrap();
                Ok(None)
            }
        })
        .unwrap();
        let mut waits = UnixStream::connect(&endpoint.path).unwrap();
        waits.write_all(b"x\n").unwrap();
        waits.shutdown(std::net::Shutdown::Write).unwrap();
        assert_eq!((next(), next()), (Ok(false), Ok(false)));
        let mut leaves = UnixStream::connect(&endpoint.path).unwrap();
        leaves.write_all(b"x\n").unwrap();
        // It leaves while its line is performed. A client that is gone before
        // that is dropped without performing anything.
        assert_eq!(next(), Ok(false));
        drop(leaves);
        assert_eq!(next(), Ok(true));
    }
}

mod acting;
mod beyond;
mod calls;
mod careful;
mod last_look;
mod lists;
mod meant;
mod programs;
mod scrolling;

/// Scripts against a window that is made up here.
mod scripts {
    use crate::client::{converse, Source, Start};
    use crate::run::{SELECT_ALL, TO_THE_END};
    use crate::script::Variables;
    use crate::{server, tcp, Endpoint};
    use std::io::Cursor;
    use std::sync::{Arc, Mutex};

    /// Role, name, x, y, and more fields as JSON.
    pub type Item = (&'static str, String, i64, i64, &'static str);

    pub fn item(role: &'static str, name: &str, x: i64, y: i64) -> Item {
        (role, name.into(), x, y, "")
    }

    /// It begins as one, and that is all that `capture` looks at.
    pub const PICTURE: &[u8] = b"\x89PNG\r\n\x1a\nand so on";

    type OnReveal = fn(&mut Vec<Item>, &str) -> Result<(), String>;
    type OnHit = fn(&[Item], &str, i64, i64) -> Option<&'static str>;
    /// Said by `on_hit`: only what the element is in gets the click.
    pub const AROUND: &str = "around";
    /// The page has made it anew since the last look.
    pub const GONE: &str = "gone";

    #[derive(Default)]
    pub struct Window {
        pub items: Vec<Item>,
        pub more: &'static str,
        /// What a click on x, y does.
        pub on_click: Option<fn(&mut Vec<Item>, i64, i64)>,
        /// What the app does when it shall show one that is out of view.
        pub on_reveal: Option<OnReveal>,
        /// What the pointer does when it comes to a place.
        pub on_move: Option<fn(&mut Vec<Item>, i64, i64)>,
        /// What a `k` line does besides.
        pub on_key: Option<fn(&mut Vec<Item>, &str)>,
        /// What the program does with an entry that nobody can click, by its id.
        pub on_pick: Option<fn(&mut Vec<Item>, &str)>,
        /// What is at a point of a page: the id, x and y. Without it clx does not know.
        pub on_hit: Option<OnHit>,
        /// So often it selects everything only after the first character has come.
        pub hasty: usize,
        /// What the wheel does, in pixels.
        pub on_scroll: Option<fn(&mut [Item], i64)>,
        /// Why a line is not done, and how often it was asked for before.
        pub refuse: Option<fn(&str, usize) -> Option<&'static str>>,
        pub asked: Vec<String>,
        pub error: Option<&'static str>,
        pub looks: usize,
        /// For so many looks it says that it will tell more.
        pub wakes: usize,
        /// For so many looks it is a browser that has not told about its page.
        pub pageless: usize,
        /// Called for every look, with its number.
        pub on_look: Option<fn(&mut Vec<Item>, usize)>,
        /// Before it says that a click can come.
        pub on_ready: Option<fn(&mut Vec<Item>)>,
        pub pointer: (i64, i64),
        /// So far from where it was sent.
        pub astray: i64,
        /// An older clx, which tells neither ids nor modes.
        pub old: bool,
        /// The field with the focus takes what is typed.
        pub takes: bool,
        /// It does not know the usual keys that select everything.
        pub old_field: bool,
        /// Everything in the field is selected.
        pub selected: bool,
        /// What `? mode` answers.
        pub mode: String,
        pub done: Vec<String>,
    }

    impl Window {
        pub fn of(items: Vec<Item>) -> Self {
            Self {
                items,
                more: r#","states":true"#,
                ..Self::default()
            }
        }

        fn type_in(&mut self, line: &str) {
            let field = self.items.iter_mut().find(|i| i.4.contains("focused"));
            let field = field.expect("typed without a focus");
            let mut new = field.4.split('"').nth(3).unwrap().to_owned();
            let selected = std::mem::take(&mut self.selected);
            let mut text = line.strip_prefix("k \"");
            if selected && self.hasty > 0 {
                self.hasty -= 1;
                text = text.map(|text| &text[1..]);
            }
            if selected && (text.is_some() || line == "k backspace") {
                new.clear();
            }
            match text {
                Some(text) => new += text.strip_suffix('"').unwrap(),
                None if line == "k backspace" && !selected => drop(new.pop()),
                None => {
                    let way = SELECT_ALL[usize::from(self.old_field)];
                    self.selected = way.last() == Some(&line);
                }
            }
            field.4 = format!(r#","value":"{new}","focused":true"#).leak();
        }

        pub fn handle(&mut self, line: &str) -> Result<Option<String>, String> {
            let before = self.asked.iter().filter(|asked| *asked == line).count();
            self.asked.push(line.into());
            if let Some(why) = self.refuse.and_then(|refuse| refuse(line, before)) {
                return Err(why.into());
            }
            if line == "? tree" || line == "? tree all" {
                self.looks += 1;
                if let Some(on_look) = self.on_look {
                    on_look(&mut self.items, self.looks);
                }
                if let Some(error) = self.error {
                    return Err(error.into());
                }
                let items: Vec<_> = self
                    .items
                    .iter()
                    .filter(|item| line.ends_with("all") || !item.4.contains(r#""out":true"#))
                    .map(|(role, name, x, y, more)| {
                        let id = match self.old || more.contains("\"id\"") {
                            true => String::new(),
                            false => format!(r#","id":"{role}{name}{x}/{y}""#),
                        };
                        format!(r#"{{"role":"{role}","text":"{name}","x":{x},"y":{y}{more}{id},"w":20,"h":10}}"#)
                    })
                    .collect();
                let lacks_page = match self.looks <= self.pageless {
                    true => r#","truncated":true,"lacks_page":true"#,
                    false => "",
                };
                return Ok(Some(format!(
                    r#"{{"app":"Demo","window":"Demo – one"{}{lacks_page},"waking":{},"items":[{}]}}"#,
                    self.more,
                    self.looks <= self.wakes,
                    items.join(",")
                )));
            }
            if line == "? pos" {
                let (x, y) = self.pointer;
                return Ok(Some(format!("{} {}", x + self.astray, y)));
            }
            if line == "? ready" && !self.old {
                if let Some(on_ready) = self.on_ready {
                    on_ready(&mut self.items);
                }
                return Ok(None);
            }
            if line == "? mode" && !self.old {
                return Ok(Some(self.mode.clone()));
            }
            if let Some(hit) = line.strip_prefix("? hit ") {
                let on_hit = self.on_hit.ok_or("bad_line: what is that")?;
                let words: Vec<_> = hit.rsplitn(3, ' ').collect();
                let [y, x, id] = words[..] else {
                    panic!("{line}");
                };
                let by = on_hit(&self.items, id, x.parse().unwrap(), y.parse().unwrap());
                return Ok(Some(match by {
                    Some(AROUND) => r#"{"around":true}"#.into(),
                    Some(GONE) => return Err("not_found: that is not there any more".into()),
                    Some(by) => format!(r#"{{"by":{by:?}}}"#),
                    None => "{}".into(),
                }));
            }
            if line.starts_with("? capture") {
                if self.old {
                    return Err("unknown query; try `? ping`, `? pos`, `? tree` or `? ocr`".into());
                }
                self.done.push(line.into());
                let png = crate::base64::encode(PICTURE);
                return Ok(Some(format!(
                    r#"{{"app":"Demo","window":"One","frame":[5,-7,3,2],"png":"{png}"}}"#
                )));
            }
            if let Some(mode) = line.strip_prefix("mode=").filter(|_| !self.old) {
                self.mode = mode.into();
            }
            if line == "k f9" || line.starts_with("mode=") && self.old || line == "? mode" {
                return Err("no such thing".into());
            }
            if let Some(id) = line.strip_prefix("reveal ") {
                let on_reveal = self.on_reveal.ok_or("not_supported: no such thing")?;
                self.done.push(line.into());
                return on_reveal(&mut self.items, id).map(|()| None);
            }
            self.done.push(line.into());
            if let (Some(on_pick), Some(id)) = (self.on_pick, line.strip_prefix("pick ")) {
                on_pick(&mut self.items, id);
            }
            if let (Some(on_scroll), Some(far)) = (self.on_scroll, line.strip_prefix("scroll ")) {
                let (way, far) = far.trim_end_matches("px").split_once(' ').unwrap();
                let far: i64 = far.parse().unwrap();
                on_scroll(&mut self.items, if way == "up" { -far } else { far });
            }
            if self.takes && line.starts_with("k ") {
                self.type_in(line);
            }
            if let Some(on_key) = self.on_key.filter(|_| line.starts_with("k ")) {
                on_key(&mut self.items, line);
            }
            if let Some(point) = line.strip_prefix("m ") {
                let point = point.trim_start_matches("to ");
                let (x, y) = point.split_once(' ').unwrap();
                let (x, y) = (x.parse().unwrap(), y.parse().unwrap());
                self.pointer = (x, y);
                if let Some(on_move) = self.on_move {
                    on_move(&mut self.items, x - 10, y - 5);
                }
            } else if line.starts_with("click") {
                if let Some(on_click) = self.on_click {
                    let (x, y) = self.pointer;
                    on_click(&mut self.items, x - 10, y - 5);
                }
            }
            Ok(None)
        }
    }

    pub struct Outcome {
        pub status: i32,
        pub out: String,
        pub err: String,
        pub done: Vec<String>,
    }

    impl Outcome {
        /// Where the pointer was for each click, as `10 5`.
        pub fn clicks(&self) -> Vec<&str> {
            let (mut at, mut clicks) = ("", Vec::new());
            for line in &self.done {
                match line.strip_prefix("m ") {
                    Some(point) => at = point.trim_start_matches("to "),
                    None if line.starts_with("click") => clicks.push(at),
                    None => {}
                }
            }
            clicks
        }
    }

    pub fn play(window: Window, script: &str, stream: bool) -> Outcome {
        play_from(window, script, stream, Start::default())
    }

    fn play_from(window: Window, script: &str, stream: bool, start: Start) -> Outcome {
        let endpoint = Endpoint::at(super::scratch("w"));
        let listener = tcp::Listener::bind(&endpoint).unwrap();
        let window = Arc::new(Mutex::new(window));
        let shared = window.clone();
        let server = std::thread::spawn(move || {
            let stream = listener.accept().unwrap();
            let _ = server::session(stream, listener.token(), |line: &str| {
                shared.lock().unwrap().handle(line)
            });
        });
        let source = match stream {
            true => Source::Stream(Box::new(Cursor::new(script.to_owned()))),
            false => Source::whole(script.as_bytes(), &start.variables)
                .unwrap_or_else(|m| panic!("{m:?}")),
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let to = tcp::connect(&endpoint).unwrap();
        let status = converse(to, start, source, &mut out, &mut err, "t");
        server.join().unwrap();
        let done = std::mem::take(&mut window.lock().unwrap().done);
        Outcome {
            status,
            out: String::from_utf8(out).unwrap(),
            err: String::from_utf8(err).unwrap(),
            done,
        }
    }

    pub fn run(window: Window, script: &str) -> Outcome {
        play(window, script, false)
    }

    pub fn mistake(script: &str) -> String {
        match Source::whole(script.as_bytes(), &Variables::new()) {
            Ok(_) => panic!("understood: {script}"),
            Err(mistake) => format!("{}: {}", mistake.line, mistake.why),
        }
    }

    pub fn table() -> Window {
        let mut window = Window::of(vec![
            item("Button", "Memory", 100, 0),
            ("Button", "% CPU".into(), 40, 0, r#","sort":"descending""#),
        ]);
        window.on_click = Some(|items, x, _| {
            if x == 40 {
                items[1].4 = match items[1].4.contains("descending") {
                    true => r#","sort":"ascending""#,
                    false => r#","sort":"descending""#,
                };
            }
        });
        window
    }

    const SORT: &str = "if not Button \"% CPU\" ascending\n  click button \"% CPU\"\nend\n\
                        wait Button \"% CPU\" ascending 2s\n";

    #[test]
    fn clicks_only_when_the_state_needs_it() {
        for stream in [false, true] {
            let o = play(table(), SORT, stream);
            assert_eq!((o.status, o.err.as_str()), (0, ""));
            assert_eq!(o.done, ["m 50 5", "click"]);
            let twice = play(table(), &SORT.repeat(2), stream);
            assert_eq!(
                twice.done.len(),
                2,
                "the second time there is nothing to do"
            );
        }
    }

    #[test]
    fn a_missing_element_is_an_error_for_every_line_that_needs_it() {
        for line in [
            "click Button \"CPU\"",
            "find Button \"CPU\"",
            "assert Button \"CPU\"",
            "assert not Button \"CPU\" ascending",
            "if Button \"CPU\" ascending\nend",
            "repeat 2 until Button \"CPU\" ascending\nend",
        ] {
            let o = run(table(), &format!("{line}\nk a\n"));
            assert_eq!((o.status, o.done.len()), (1, 0), "{line}");
            assert!(
                o.err.contains("similar: Button \"% CPU\" descending"),
                "{}",
                o.err
            );
        }
    }

    pub fn close_buttons() -> Window {
        Window::of(vec![
            item("Button", "Close", 10, 100),
            item("Button", "Close", 90, 21),
            item("Button", "Close", 10, 20),
            // On the last one, so not one more.
            item("StaticText", "Close", 10, 100),
        ])
    }

    #[test]
    fn several_matches_need_a_choice() {
        let o = run(close_buttons(), "click \"Close\"");
        assert_eq!((o.status, o.done.len()), (1, 0));
        assert!(o.err.contains("3 elements match"), "{}", o.err);
        for (which, points) in [
            ("click first button \"Close\"", &["m 20 25"][..]),
            ("click last button \"Close\"", &["m 20 105"]),
            ("click button \"Close\" #2", &["m 100 26"]),
            ("click all \"Close\"", &["m 20 25", "m 100 26", "m 20 105"]),
        ] {
            let o = run(close_buttons(), which);
            let moves: Vec<_> = o.done.iter().filter(|l| l.starts_with('m')).collect();
            assert_eq!(
                (o.status, moves),
                (
                    0,
                    points
                        .iter()
                        .map(|p| p.to_string())
                        .collect::<Vec<_>>()
                        .iter()
                        .collect()
                ),
                "{which}: {}",
                o.err
            );
        }
    }

    #[test]
    fn the_same_thing_three_times_is_one() {
        let sorted = ("Button", "CPU".to_string(), 0, 0, r#","sort":"ascending""#);
        let window = || {
            let twin = item("Button", "CPU", 0, 0);
            Window::of(vec![sorted.clone(), twin.clone(), twin])
        };
        let o = run(
            window(),
            "find button \"CPU\"\nassert button \"CPU\" ascending",
        );
        assert_eq!(
            (o.status, o.out.as_str()),
            (0, "Button \"CPU\" ascending  at 10 5\n")
        );
        for which in ["", "uniq ", "first ", "last ", "all "] {
            let o = run(window(), &format!("click {which}button \"CPU\""));
            assert_eq!((o.status, o.done.len()), (0, 2), "{which}: {}", o.err);
        }
    }

    const IDS: [&str; 5] = [
        r#","id":"a""#,
        r#","id":"b""#,
        r#","id":"c""#,
        r#","id":"d""#,
        r#","id":"e""#,
    ];

    fn rows(names: usize) -> Window {
        let row = |n: usize| ("Button", "Remove".to_string(), 0, n as i64 * 30, IDS[n]);
        Window::of((0..names).map(row).collect())
    }

    #[test]
    fn click_all_never_takes_a_row_that_came_later() {
        let mut window = rows(3);
        // The clicked row goes, the others move up, and a new one comes into view.
        window.on_click = Some(|items, _, y| {
            items.retain(|i| i.3 != y);
            let fresh = IDS
                .iter()
                .rev()
                .find(|id| items.iter().all(|i| i.4 != **id));
            items.push(("Button", "Remove".into(), 0, 0, fresh.unwrap()));
            for (n, i) in items.iter_mut().enumerate() {
                i.3 = n as i64 * 30;
            }
        });
        let o = run(window, "click all button \"Remove\"\nfind button");
        // Each time the first row, because the next one is there then.
        let clicks = ["m 10 5", "click", "m 10 5", "click", "m 10 5", "click"];
        assert_eq!(
            (o.status, &o.done[..]),
            (0, &clicks.map(String::from)[..]),
            "{}",
            o.err
        );
    }

    #[test]
    fn click_all_does_not_click_one_twice() {
        // The first one opens and pushes the second out of sight.
        let mut window = rows(2);
        window.on_click = Some(|items, _, _| items.truncate(1));
        let o = run(window, "click all button \"Remove\"");
        assert_eq!((o.status, o.done.len()), (1, 2));
        assert!(o.err.contains("did 1 of 2, then stopped"), "{}", o.err);

        let mut old = rows(2);
        old.old = true;
        old.items.iter_mut().for_each(|i| i.4 = "");
        let o = run(old, "click all button \"Remove\"");
        assert_eq!((o.status, o.done.len()), (1, 0));
        assert!(o.err.contains("update CapsLockX"), "{}", o.err);
    }

    #[test]
    fn a_mode_is_for_one_script_or_nothing_is_done() {
        for script in ["mode=human\nk a", "speed=human\nk a"] {
            let o = run(table(), script);
            assert_eq!(
                (o.status, &o.done[..]),
                (0, &["mode=human".to_string(), "k a".into()][..])
            );
            let mut old = table();
            old.old = true;
            let o = run(old, script);
            assert_eq!((o.status, o.done.len()), (1, 0));
            assert!(o.err.contains("cannot keep a mode"), "{}", o.err);
        }
        let o = run(table(), "kbd=laptop\nspeed=human mousemode=trackpad");
        assert_eq!(o.done, ["kbd=laptop", "mode=human mousemode=trackpad"]);
        for bad in [
            "k a\nmode=quick",
            "mode=human kbd=piano",
            "mousemode=",
            "mode=human x",
        ] {
            assert!(mistake(bad).contains("is not a setting"), "{bad}");
        }
    }

    #[test]
    fn slow_typing_looks_after_the_focus() {
        let text = "one two three four five six seven";
        let script = format!("mode=human\nfill last \"City\" with \"{text}\"");
        let o = run(form(), &script);
        let typed = |o: &Outcome| -> String {
            let part = |l: &String| {
                l.strip_prefix("k \"")
                    .map(|t| t.trim_end_matches('"').to_owned())
            };
            o.done.iter().filter_map(part).collect()
        };
        assert_eq!(typed(&o), text);
        assert!(o.done.iter().filter(|l| l.starts_with("k \"")).count() > 1);
        // Something else takes the focus after a while.
        let mut window = form();
        window.on_look = Some(|items, n| {
            if n == 5 {
                items[2].4 = r#","value":"old""#;
            }
        });
        let o = run(window, &script);
        assert_eq!(o.status, 1);
        assert!(o.err.contains("lost the focus after"), "{}", o.err);
        assert!(text.starts_with(&typed(&o)) && typed(&o).len() < text.len());
    }

    #[test]
    fn click_all_follows_what_moves_up() {
        let mut window = Window::of(
            (0..4)
                .map(|n| ("Button", "Remove".into(), 0, n * 30, IDS[n as usize]))
                .collect(),
        );
        window.on_click = Some(|items, _, y| {
            items.retain(|i| i.3 != y);
            for (n, i) in items.iter_mut().enumerate() {
                i.3 = n as i64 * 30;
            }
        });
        let o = run(
            window,
            "click all button \"Remove\"\nassert not button \"Remove\"",
        );
        assert_eq!((o.status, o.done.len()), (0, 8), "{}", o.err);
    }

    #[test]
    fn click_all_stops_when_it_loses_track() {
        let mut window = Window::of((0..4).map(|n| item("Button", "Open", 0, n * 30)).collect());
        window.on_click = Some(|items, _, _| items.truncate(2));
        let o = run(window, "click all button \"Open\"");
        assert_eq!((o.status, o.done.len()), (1, 4));
        assert!(o.err.contains("did 2 of 4"), "{}", o.err);
        // Not all was read, so nobody knows which is the first or the second.
        for which in ["click first \"Close\"", "click \"Close\" #2"] {
            let mut window = close_buttons();
            window.more = r#","states":true,"truncated":true"#;
            assert_eq!(run(window, which).done.len(), 0);
        }
    }

    #[test]
    fn if_exists_skips_nothing_but_absence() {
        let o = run(table(), "click button \"Restore\" if exists\nk a");
        assert_eq!((o.status, o.done), (0, vec!["k a".to_string()]));
        let line = "click \"Close\" if exists";
        assert_eq!(run(close_buttons(), line).status, 1);
        let mut window = table();
        window.error = Some("clx has no Accessibility permission");
        assert_eq!(run(window, line).status, 1);
        let mut window = table();
        window.more = r#","states":true,"truncated":true"#;
        let o = run(window, line);
        assert_eq!(o.status, 1);
        assert!(
            o.err.contains("only a part of the window was read"),
            "{}",
            o.err
        );
    }

    #[test]
    fn stars_match_names_that_change() {
        let window = || {
            Window::of(vec![
                item("Button", "Connected 4", 0, 0),
                item("StaticText", "5 * 3", 0, 40),
            ])
        };
        for name in ["Connected *", "*nected*", "*4", "C*n*d*4", "*"] {
            let o = run(window(), &format!("click button \"{name}\""));
            assert_eq!(o.status, 0, "{name}: {}", o.err);
        }
        for name in ["connected *", "Connected", "*3", "Connected 4*4"] {
            assert_eq!(
                run(window(), &format!("click button \"{name}\"")).status,
                1,
                "{name}"
            );
        }
        assert_eq!(run(window(), r#"assert text "5 \* 3""#).status, 0);
        assert_eq!(run(window(), r#"assert text "\* 3""#).status, 1);
    }

    #[test]
    fn a_wait_ends_when_it_is_true_or_out_of_time() {
        let mut window = table();
        window.on_look = Some(|items, n| {
            if n == 3 {
                items.push(item("StaticText", "Done", 0, 90));
            }
        });
        assert_eq!(run(window, "wait text \"Done\" 1m5s").status, 0);
        let o = run(table(), "waitfor \"Done\" 200ms\nk a");
        assert_eq!((o.status, o.done.len()), (3, 0));
        assert!(
            o.err.starts_with("t: line 1: waited 200ms in vain"),
            "{}",
            o.err
        );
        let mut window = table();
        window.error = Some("the front application has no window accessibility can see");
        assert_eq!(run(window, "wait \"Done\" 200ms").status, 3);
        let mut window = table();
        window.error = Some("clx has no Accessibility permission");
        let start = std::time::Instant::now();
        assert_eq!(run(window, "wait not \"Done\" 30s").status, 1);
        assert!(start.elapsed().as_secs() < 5, "no use to wait for that");
    }

    #[test]
    fn a_click_can_wait_for_its_element() {
        let late = || {
            let mut window = table();
            window.on_look = Some(|items, n| match n {
                3 => items.push(("Button", "Save".into(), 0, 90, r#","enabled":false"#)),
                5 => items[2].4 = "",
                _ => {}
            });
            window
        };
        for line in [
            "click \"Save\" 3s",
            "click first button \"Save\" 3s if exists",
        ] {
            let o = run(late(), line);
            assert_eq!(
                (o.status, o.done),
                (0, vec!["m 10 95".into(), "click".into()]),
                "{line}"
            );
        }
        assert_eq!(run(late(), "click \"Save\"").status, 1);
        let o = run(late(), "click \"Gone\" 200ms");
        assert_eq!((o.status, o.done.len()), (3, 0));
        assert!(
            o.err.contains("waited 200ms in vain: no \"Gone\""),
            "{}",
            o.err
        );
        assert_eq!(run(late(), "click \"Gone\" 200ms if exists").status, 0);
        // Being there several times is not being absent.
        assert_eq!(
            run(close_buttons(), "click \"Close\" 200ms if exists").status,
            3
        );
    }

    #[test]
    fn the_next_click_waits_until_things_stand_still() {
        let mut window = Window::of(vec![item("Button", "A", 0, 0), item("Button", "B", 0, 40)]);
        // B moves down after A was clicked, and that shows only one look later.
        window.on_look = Some(|items, n| {
            if n == 3 {
                items[1].3 = 80;
            }
        });
        let o = run(window, "click \"A\"\nclick \"B\"");
        assert_eq!(o.done, ["m 10 5", "click", "m 10 85", "click"]);
    }

    #[test]
    fn no_click_when_the_pointer_is_elsewhere() {
        let mut window = table();
        window.astray = 40;
        let o = run(window, "click \"Memory\"");
        assert_eq!((o.status, o.done), (1, vec!["m 110 5".to_string()]));
        assert!(o.err.contains("it is at 150 5"), "{}", o.err);
        // Nobody wants to work against a hand.
        let mut window = table();
        window.astray = 40;
        let o = run(window, "click \"Memory\" if possible\nk a");
        assert_eq!((o.status, o.done), (1, vec!["m 110 5".to_string()]));
    }

    #[test]
    fn short_words_stand_for_roles_only() {
        let window = || {
            let mut items = vec![
                item("Button", "btn", 0, 0),
                item("StaticText", "txt", 0, 40),
            ];
            items.push(("CheckBox", "Wrap".into(), 0, 80, r#","value":"1""#));
            Window::of(items)
        };
        for (line, found) in [
            ("find btn \"btn\"", "Button \"btn\""),
            ("find TXT \"txt\"", "Text \"txt\""),
            ("find chkbox", "CheckBox \"Wrap\" on"),
        ] {
            let o = run(window(), line);
            // Where, is another matter: a checkbox has its place elsewhere on macOS.
            let out = o.out.split("  at ").next();
            assert_eq!((o.status, out), (0, Some(found)), "{line}: {}", o.err);
        }
        let o = run(window(), "click btn \"button\"");
        assert!(o.err.contains("no button \"button\""), "{}", o.err);
        let o = run(form(), "fill last inputbox \"City\" with \"old\"");
        assert_eq!((o.status, o.done.len()), (0, 4), "{}", o.err);
    }

    #[test]
    fn the_last_window_is_gone_too() {
        for (script, status) in [
            ("wait not window \"Demo\" 100ms", 0),
            ("assert not window \"Demo\"", 0),
            ("assert window \"Demo\"", 1),
            ("if window \"Demo\"\nfail \"no\"\nend", 0),
            // Without a window nobody knows about these.
            ("assert not app \"Demo\"", 1),
            ("assert not button \"Save\"", 1),
            ("wait not button \"Save\" 100ms", 3),
        ] {
            let mut window = table();
            window.error = Some("no_window: the application in front has no window");
            let o = run(window, script);
            assert_eq!(o.status, status, "{script}: {}", o.err);
        }
    }

    #[test]
    fn the_window_is_closed_only_by_its_role() {
        let window = || {
            Window::of(vec![
                item("WindowButton", "Close", 0, 0),
                item("Button", "Close", 0, 40),
            ])
        };
        for line in ["find \"Close\"", "find button \"Close\""] {
            let o = run(window(), line);
            assert_eq!(o.out, "Button \"Close\"  at 10 45\n", "{line}: {}", o.err);
        }
        let o = run(window(), "find windowbutton \"Close\"");
        assert_eq!(o.out, "WindowButton \"Close\"  at 10 5\n", "{}", o.err);
        assert_eq!(run(window(), "find").out.matches("Close").count(), 2);
    }

    #[test]
    fn repeat_has_an_end() {
        let o = run(table(), "repeat 3\nk a\nend");
        assert_eq!((o.status, o.done.len()), (0, 3));
        let o = run(table(), "repeat 3 until \"Done\"\nk a\nend\nk b");
        assert_eq!((o.status, o.done.len()), (3, 3));
        let o = run(
            table(),
            "repeat 3 until button \"% CPU\" ascending\nclick button \"% CPU\"\nend",
        );
        assert_eq!((o.status, o.done.len()), (0, 2), "{}", o.err);
    }

    #[test]
    fn else_print_and_fail() {
        let o = run(
            table(),
            "if app \"Other\"\nprint \"yes\"\nelse\nprint \"no\"\nfail \"wrong app\"\nend\nk a",
        );
        assert_eq!((o.status, o.out.as_str(), o.done.len()), (1, "no\n", 0));
        assert_eq!(o.err, "t: line 5: wrong app\n");
        assert_eq!(
            run(table(), "assert window \"Demo*\"\nassert not app \"Dem\"").status,
            0
        );
    }

    #[test]
    fn the_first_failure_ends_every_script() {
        for stream in [false, true] {
            let o = play(table(), "k b\nk f9\nk a", stream);
            assert_eq!((o.status, o.done), (1, vec!["k b".to_string()]));
        }
    }

    #[test]
    fn states_of_switches() {
        let window = || {
            let switch = ("CheckBox", "Wrap".to_string(), 0, 0, r#","value":"1""#);
            let several = ("CheckBox", "All".to_string(), 0, 60, r#","value":"2""#);
            let field = (
                "TextField",
                "Name".to_string(),
                0,
                20,
                r#","value":"water 5""#,
            );
            let off = ("Button", "Save".to_string(), 0, 40, r#","enabled":false"#);
            Window::of(vec![switch, field, off, several])
        };
        for (line, status) in [
            ("assert checkbox \"All\" mixed", 0),
            ("assert not checkbox \"All\" on", 0),
            ("assert checkbox \"All\" off", 1),
            ("read \"All\" into $all\nassert $all is \"mixed\"", 0),
            ("assert checkbox \"Wrap\" on", 0),
            ("assert \"Wrap\" off", 1),
            ("assert not \"Wrap\" off", 0),
            ("assert TextField \"Name\" value \"water *\"", 0),
            ("assert not TextField \"Name\" on", 1),
            ("assert \"Save\" disabled", 0),
            ("click \"Save\"", 1),
        ] {
            assert_eq!(run(window(), line).status, status, "{line}");
        }
        let mut old = window();
        old.more = "";
        let o = run(old, "if \"Wrap\" on\nend");
        assert_eq!(o.status, 1);
        assert!(o.err.contains("update CapsLockX"), "{}", o.err);
    }

    /// A form: a click gives the focus, `k` types. The name is the label.
    pub fn form() -> Window {
        let field = |name: &str, y| ("TextArea", name.to_string(), 0, y, r#","value":"old""#);
        let mut window = Window::of(vec![
            field("City", 0),
            field("Search *", 20),
            field("City", 40),
        ]);
        window.on_click = Some(|items, _, y| {
            for i in items.iter_mut() {
                i.4 = match i.3 == y {
                    true => r#","value":"old","focused":true"#,
                    false => r#","value":"old""#,
                };
            }
        });
        window
    }

    #[test]
    fn types_only_into_the_field_with_the_focus() {
        // The made up fields never take the text, so it says what they hold.
        let o = run(form(), r#"fill inputbox "Search \*" with "a \"b\"\\\n5*""#);
        let select = SELECT_ALL[0][0];
        assert_eq!(o.done, ["m 10 25", "click", select, r#"k "a \"b\"\\\n5*""#]);
        assert_eq!(o.status, 1);
        assert!(
            o.err
                .contains(r#"typed, but TextArea "Search \*" holds "old""#),
            "{}",
            o.err
        );
        // Already as wanted afterwards.
        let o = run(form(), "fill all inputbox \"City\" with \"old\"");
        assert_eq!(o.status, 0, "{}", o.err);
        assert_eq!(o.done.iter().filter(|l| *l == "k \"old\"").count(), 2);

        let mut deaf = form();
        deaf.on_click = None;
        let o = run(deaf, "fill last \"City\" with \"x\"");
        assert_eq!(
            (o.status, o.done),
            (1, vec!["m 10 45".into(), "click".into()])
        );
        assert!(o.err.contains("did not get the focus"), "{}", o.err);
    }

    #[test]
    fn a_field_that_cannot_select_all_is_emptied_in_another_way() {
        for (text, typed) in [("new", "k \"new\""), ("", "k backspace")] {
            let mut window = form();
            (window.takes, window.old_field) = (true, true);
            let script = format!(
                "fill first 'City' with '{text}'\nassert inputbox 'City' #1 value '{text}'"
            );
            let o = run(window, &script);
            assert_eq!(o.status, 0, "{}", o.err);
            let typed = o.done.iter().filter(|line| *line == typed).count();
            assert_eq!(typed, 2, "{:?}", o.done);
        }
    }

    /// Edge takes the first key for the list of what was written there before.
    #[test]
    fn a_field_that_misses_the_first_key_is_emptied_all_the_same() {
        let mut window = form();
        window.takes = true;
        window.on_key = Some(|items, line| {
            static LOST: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            if line == "k backspace" && LOST.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0
            {
                let field = items.iter_mut().find(|item| item.4.contains("focused"));
                field.unwrap().4 = r#","value":"old","focused":true"#;
            }
        });
        let o = run(window, "fill first \"City\" with \"\"");
        assert_eq!((o.status, o.err.as_str()), (0, ""));
        let sent = |key: &str| o.done.iter().filter(|line| *line == key).count();
        assert_eq!((sent("k backspace"), o.clicks().len()), (2, 1));
    }

    #[test]
    fn variables_go_where_a_text_can_stand() {
        for stream in [false, true] {
            let mut window = form();
            window.takes = true;
            let script = r#"
                let $what = "tea"
                let $what = $what " *2"
                fill first inputbox "City" with "hot " $what
                read inputbox "City" #1 into $got
                print "got " $got "!"
                if $got is "hot *"
                  wait inputbox "City" #1 value $got 1s
                  assert not $got is "tea"
                end
                k 'say "hi" ' $what
            "#;
            let o = play(window, script, stream);
            assert_eq!((o.status, o.err.as_str()), (0, ""));
            assert_eq!(o.out, "got hot tea *2!\n");
            for line in [r#"k "hot tea *2""#, r#"k "say \"hi\" tea *2""#] {
                assert!(o.done.iter().any(|done| done == line), "{:?}", o.done);
            }
        }
        // A star in a variable is no wildcard.
        let star = "let $n = \"M*\"\nassert not button $n\nassert button \"M*\"";
        assert_eq!(run(table(), star).status, 0);
        let start = Start {
            variables: [("n".to_string(), "Memory".to_string())].into(),
            ..Start::default()
        };
        let o = play_from(table(), "click button $n", false, start);
        assert_eq!((o.status, o.done.len()), (0, 2), "{}", o.err);
    }

    #[test]
    fn a_variable_without_a_value_is_an_error() {
        assert!(mistake("k a\nprint $x").contains("2: $x has no value yet"));
        assert!(mistake("let $x = $x").contains("1: $x has no value"));
        assert!(mistake("read \"A\" into x").contains("into $name"));
        assert!(mistake("let x = \"a\"").contains("let $name"));
        assert!(mistake("let $x = \"a\"\nwait $x is \"b\" 2s").contains("does not change"));
        // It may have been skipped.
        let o = run(table(), "if \"none\"\nlet $x = \"a\"\nend\nprint $x\nk a");
        assert_eq!((o.status, o.done.len()), (64, 0));
        assert!(o.err.contains("line 4: $x has no value"), "{}", o.err);
        // `$5` is no variable, and within quotes nothing is.
        let o = run(table(), "print \"$x costs $5\"");
        assert_eq!(o.out, "$x costs $5\n");
        // Where there is one, nobody means the characters.
        for line in [
            "print \"$x costs $5\"",
            "k \"a\" $x \"$x\"",
            "click button \"for $x\" if possible",
            "capture to \"C:\\temp\\$x.png\"",
            "if \"$x\"\nend",
        ] {
            let why = mistake(&format!("let $x = \"tea\"\n{line}"));
            assert!(
                why.contains("2: within quotes, `$x` is not"),
                "{line}: {why}"
            );
        }
        assert!(mistake("print \"it was $LAST_ERROR\"").contains("is not the variable"));
        // Also if it comes only further down, or in the next round.
        let why = mistake("print \"a\"\nprint \"round $n\"\nlet $n = \"1\"");
        assert!(why.contains("2: within quotes, `$n` is not"), "{why}");
        let why = mistake("repeat 2\nprint \"$n\"\nread \"A\" into $n\nend");
        assert!(why.contains("2: within quotes, `$n` is not"), "{why}");
        let script = "let $x = \"$y\"\nprint \"\\$x costs \" $x\n# \"$x\"";
        assert_eq!(run(table(), script).out, "$x costs $y\n");
        // A tab could come from anywhere.
        let mut window = form();
        window.takes = true;
        let o = run(window, "let $t = \"\\t\"\nfill first \"City\" with $t");
        assert_eq!((o.status, o.done.len()), (1, 0), "{}", o.err);
    }

    #[test]
    fn a_name_can_be_put_together() {
        let window = || {
            let names = ["Page 3 of 9", "Page 31 of 9", "Page *", "Page"];
            let buttons = names
                .iter()
                .zip(0..)
                .map(|(name, n)| item("Button", name, 0, 20 * n));
            Window::of(buttons.collect())
        };
        for (value, line, clicks) in [
            ("3", "click button \"Page \" $n \" of *\"", vec!["10 5"]),
            ("31 of", "click \"Page \" $n \" 9\"", vec!["10 25"]),
            // A star that comes from a variable is only a star.
            ("\\*", "click \"Page \" $n", vec!["10 45"]),
            ("", "click \"Page \" $n if possible", vec![]),
        ] {
            let o = run(window(), &format!("let $n = \"{value}\"\n{line}"));
            assert_eq!(o.clicks(), clicks, "{line}: {}", o.err);
            assert_eq!(
                o.status,
                i32::from(clicks.is_empty()) * 64,
                "{line}: {}",
                o.err
            );
        }
        let script = "let $n = \"3\"\nlet $of = \"9\"\nassert $n is \"3\"\n\
                      assert button $n \"4\" or button \"Page \" $n \" of \" $of";
        assert_eq!(run(window(), script).status, 0);
        let o = run(
            window(),
            "let $n = \"4\"\nclick button \"Page \" $n \" of *\"",
        );
        assert!(o.err.contains("no button \"Page 4 of *\""), "{}", o.err);
        assert!(mistake("click \"Save\" \"Cancel\"").contains("two names"));
        // Found before anything is done, though $n is only known later.
        let script = "read \"Page\" into $n\nclick \"\\q\" $n";
        assert!(mistake(script).contains("stands for nothing"));
    }

    #[test]
    fn an_empty_variable_names_nothing() {
        let window = || Window::of(vec![item("Button", "", 0, 0)]);
        let o = run(window(), "let $x = \"\"\nclick button $x if exists");
        assert_eq!((o.status, o.done.len()), (64, 0));
        assert!(o.err.contains("$x is empty"), "{}", o.err);
    }

    #[test]
    fn k_joins_texts_as_other_lines_do() {
        let script = r#"
            k "a" "b"
            k "5 \* 3 is 15"
            tell 'it\'s "done"'
            retype "tea\n"
            k "
            k c-'
            k $
        "#;
        let o = run(table(), script);
        let done: Vec<_> = o.done.iter().map(|line| line.trim()).collect();
        assert_eq!(
            done,
            [
                "",
                "k \"ab\"",
                "k \"5 * 3 is 15\"",
                "tell \"it's \\\"done\\\"\"",
                "retype \"tea\\n\"",
                "k \"",
                "k c-'",
                "k $",
                "",
            ],
            "{}",
            o.err
        );
        // Not typed as it is.
        assert!(mistake("let $n = \"5\"\nk \"size \" $n \" 5\" wide\"").contains("2: a closing"));
        for (line, why) in [
            ("k \"say \"hi\"\"", "1: `hi` is not understood"),
            ("k \"a\" + \"b\"", "1: `+` is not understood"),
            ("k \"C:\\Users\"", "1: `\\U` stands for nothing"),
            ("click \"50 \\% off\"", "1: `\\%` stands for nothing"),
        ] {
            assert!(mistake(line).starts_with(why), "{line}: {}", mistake(line));
        }
    }

    #[test]
    fn an_empty_field_holds_nothing() {
        let window = || {
            Window::of(vec![
                ("TextField", "City".into(), 0, 0, r#","label":"City""#),
                (
                    "TextField",
                    "Key".into(),
                    0,
                    40,
                    r#","label":"Key","secret":true"#,
                ),
                ("Button", "Mute".into(), 0, 80, r#","value":"1""#),
                ("Button", "Save".into(), 0, 120, r#","covered":true"#),
            ])
        };
        for (line, status) in [
            ("assert inputbox \"City\" value \"\"", 0),
            ("assert inputbox \"City\" value \"City\"", 1),
            ("assert inputbox \"Key\" value \"\"", 1),
            ("assert button \"Mute\" on", 0),
            ("click button \"Save\"", 1),
            ("click button \"Save\" if exists", 1),
        ] {
            let o = run(window(), line);
            assert_eq!((o.status, o.done.len()), (status, 0), "{line}: {}", o.err);
        }
    }

    #[test]
    fn single_quotes_do_the_same() {
        let o = run(table(), r"click button 'Memory'");
        assert_eq!((o.status, o.done.len()), (0, 2), "{}", o.err);
        let o = run(table(), r#"print 'it\'s "5" *'"#);
        assert_eq!(o.out, "it's \"5\" *\n");
        let quote = || Window::of(vec![item("Button", r#"Say \"hi\""#, 0, 0)]);
        assert_eq!(run(quote(), r#"click 'Say "hi"'"#).status, 0);
        assert!(run(quote(), "click 'Say'").err.contains(r#"no "Say""#));
        assert!(mistake("click 'Memory").contains("a closing ' is missing"));
        // That is for clx, as before.
        let o = run(table(), "k \"it's\"");
        assert_eq!(o.done, ["k \"it's\""]);
        let o = run(table(), "let $x = 'a'\nretype 'te' $x\nretype \"tea\"");
        assert_eq!(o.done, ["retype \"tea\"", "retype \"tea\""]);
    }

    #[test]
    fn a_byte_order_mark_is_not_part_of_the_line() {
        for stream in [false, true] {
            let o = play(table(), "\u{feff}? pos\r\nk a", stream);
            assert_eq!((o.status, o.out.as_str()), (0, "0 0\n"), "{}", o.err);
        }
    }

    #[test]
    fn type_into_adds_to_what_is_there() {
        let mut window = form();
        window.takes = true;
        let o = run(window, "type ' tea' into inputbox 'Search *' 1s");
        assert_eq!(o.status, 0, "{}", o.err);
        assert_eq!(o.done, ["m 10 25", "click", TO_THE_END, "k \" tea\""]);
        // Not taken by the field.
        let o = run(form(), "type 'tea' into first 'City'");
        assert!(o.err.contains("typed, but"), "{}", o.err);
        assert!(mistake("fill 'tea' into 'City'").contains("with"));
        assert!(mistake("type 'a\\t' into 'City'").contains("tab"));
    }

    #[test]
    fn a_field_that_grows_is_still_the_same() {
        let state = r#","value":"","id":"a""#;
        let mut window = Window::of(vec![("TextArea", "Rich".into(), 0, 0, state)]);
        window.on_click = Some(|items, _, _| {
            items[0].4 = r#","value":"tea","id":"a","focused":true"#;
        });
        window.on_look = Some(|items, _| {
            if items[0].4.contains("focused") {
                items[0].2 += 3;
            }
        });
        let o = run(window, "fill inputbox 'Rich' with 'tea'");
        assert_eq!(o.status, 0, "{}", o.err);
    }

    #[test]
    fn beside_means_the_same_row() {
        let window = || {
            let mut items = vec![];
            for (n, name) in ["tea", "water", "milk"].into_iter().enumerate() {
                let y = n as i64 * 30;
                items.push(item("StaticText", name, 0, y));
                items.push(item("Button", "Edit", 100, y + 3));
                items.push(item("Button", "Remove", 200, y));
            }
            // Around all of them.
            items.push(("Table", "list".into(), 0, 0, r#","w":300,"h":90"#));
            Window::of(items)
        };
        let o = run(window(), "click button \"Remove\" beside text \"water\"");
        assert_eq!((o.status, &o.done[0][..]), (0, "m 210 35"), "{}", o.err);
        for (line, status) in [
            ("click button beside text \"water\"", 1),
            ("click first button beside text \"water\"", 0),
            ("click button \"Remove\" beside button \"Edit\"", 1),
            ("click button \"Remove\" beside button \"Edit\" #3", 0),
            ("click button \"Remove\" beside \"juice\" if exists", 0),
            ("assert not button \"Remove\" beside \"juice\"", 0),
            ("assert button \"Remove\" beside \"milk\" enabled", 0),
            ("assert Table \"list\" beside \"milk\"", 1),
        ] {
            let o = run(window(), line);
            assert_eq!(o.status, status, "{line}: {}", o.err);
        }
        // All that is in the row.
        let o = run(window(), "find beside text \"water\"");
        let names: Vec<_> = o
            .out
            .lines()
            .map(|l| l.split_once("  ").unwrap().0)
            .collect();
        let row = [
            "Button \"Edit\" beside text \"water\"",
            "Button \"Remove\" beside text \"water\"",
        ];
        assert_eq!(names, row, "{}", o.err);
    }

    #[test]
    fn reads_no_password_and_nothing_that_was_cut() {
        let long = format!(r#","value":"{}","length":30000"#, "a".repeat(200)).leak();
        let window = || {
            Window::of(vec![
                ("TextField", "Code".into(), 0, 0, r#","secret":true"#),
                ("TextField", "Long".into(), 0, 20, &*long),
                ("CheckBox", "Wrap".into(), 0, 40, r#","value":"1""#),
                item("TextField", "Empty", 0, 60),
            ])
        };
        for (name, text) in [("Wrap", "on"), ("Empty", "")] {
            let o = run(
                window(),
                &format!("read \"{name}\" into $x\nprint \"<\" $x \">\""),
            );
            assert_eq!(o.out, format!("<{text}>\n"), "{}", o.err);
        }
        for name in ["Code", "Long", "None"] {
            let o = run(window(), &format!("read \"{name}\" into $x"));
            assert_eq!(o.status, 1, "{name}");
        }
    }

    #[test]
    fn types_nothing_when_it_should_not() {
        let mut window = form();
        window.items[0].4 = r#","secret":true"#;
        window.items[1].4 = r#","enabled":false"#;
        window.items.push(item("TextField", "Free", 0, 60));
        let items = window.items;
        for (line, status) in [
            ("fill inputbox \"Zip\" with \"x\"", 1),
            ("fill inputbox \"Zip\" with \"x\" if exists", 0),
            ("fill inputbox \"City\" with \"x\" if exists", 1),
            ("fill first inputbox \"City\" with \"x\"", 1),
            ("type \"x\" into all inputbox \"City\"", 1),
            ("type \"x\" into inputbox \"Search*\"", 1),
            ("fill inputbox \"Free\" with \"a\\nb\"", 1),
            // What is in a field is not its name.
            ("fill inputbox \"old\" with \"x\"", 1),
        ] {
            let o = run(Window::of(items.clone()), line);
            assert_eq!((o.status, o.done.len()), (status, 0), "{line}: {}", o.err);
        }
        let mut old = form();
        old.more = "";
        assert_eq!(run(old, "fill first \"City\" with \"x\"").done.len(), 0);
        assert!(mistake("fill button \"City\" with \"x\"").contains("needs an inputbox"));
        // One adds, and the other replaces.
        for line in ["type \"City\"", "type inputbox \"City\" with \"x\""] {
            assert!(mistake(line).contains("or `fill inputbox"), "{line}");
        }
    }

    #[test]
    fn find_prints_what_a_script_can_name() {
        let o = run(close_buttons(), "find button");
        assert_eq!(
            o.out,
            "Button \"Close\" #1  at 20 25\nButton \"Close\" #2  at 100 26\nButton \"Close\" #3  at 20 105\n"
        );
        let all = run(table(), "find").out;
        assert!(
            all.starts_with("app \"Demo\"\nwindow \"Demo – one\"\n"),
            "{all}"
        );
        assert!(
            all.contains("Button \"% CPU\" descending  at 50 5"),
            "{all}"
        );
        for word in ["app", "window"] {
            assert!(mistake(&format!("find {word}")).contains("first two lines of `find`"));
        }
    }

    #[test]
    fn mistakes_are_found_before_anything_happens() {
        for (script, why) in [
            ("k a\nif \"A\"", "2: its `end` is missing"),
            ("end", "1: `end` without"),
            ("repeat 2\nelse\nend", "2: `else` without"),
            ("repeat\nend", "1: say how often"),
            ("repeat 0\nend", "1: say how often"),
            ("repeat 9999\nend", "1: say how often"),
            ("click Button \"Save", "1: a closing \" is missing"),
            (
                "click button Save",
                "1: `Save` is not understood here; names go in",
            ),
            ("click first button \"A\" #2", "1: say either"),
            (
                "click \"A\" if \"B\"",
                "1: only `if exists` or `if possible`",
            ),
            (
                "click \"A\" timeout",
                "1: write a time after it: `timeout 2s`",
            ),
            ("click \"A\" timeout 5", "1: write a time after it"),
            (
                "click \"A\" 1s timeout 2s",
                "1: `timeout` is not understood",
            ),
            (
                "click \"A\" if exists if possible",
                "1: `if` is not understood",
            ),
            (
                "k enter if exists",
                "1: `timeout`, `if exists` and `if possible` are",
            ),
            ("k \"a\" \"b\" timeout 2s", "1: `timeout`, `if exists` and"),
            ("w 500ms if possible", "1: `timeout`, `if exists` and"),
            ("scroll down 5 timeout 2s", "1: `timeout`, `if exists` and"),
            ("print \"a\" if possible", "1: `timeout`, `if exists` and"),
            ("let $a = \"a\" 2s", "1: `timeout`, `if exists` and"),
            ("if \"A\" if exists\nend", "1: an `if` has an `else`"),
            (
                "repeat 3 until \"A\" 5s\nend",
                "1: a `repeat` ends after so many",
            ),
            (
                "let $a = \"a\"\nif $a is \"b\" 2s\nend",
                "2: a variable does not change",
            ),
            (
                "let $a = \"a\"\nassert $a is \"b\" 2s",
                "2: a variable does not change",
            ),
            (
                "let $LAST_ERROR = \"a\"",
                "1: $LAST_ERROR is for clx-do itself",
            ),
            ("read \"A\" into $LAST_ERROR", "1: $LAST_ERROR is for"),
            ("let $CLX_VERSION = \"a\"", "1: $CLX_VERSION is for"),
            ("click buton \"A\"", "1: `buton` is no role; write `button`"),
            (
                "wait not progressbar 9s",
                "1: `progressbar` is no role; write `progressindicator`",
            ),
            ("if windows\nend", "1: `windows` is no role; `find` prints"),
            (
                "if Window \"A\"\nend",
                "1: `window` is written in small letters",
            ),
            ("click \"A\" x0", "1: click once to 1000 times"),
            ("click \"A\" x1001", "1: click once to 1000 times"),
            ("click \"A\" r l", "1: say either `r` or `l`"),
            ("click \"A\" x2 x3", "1: say either `x2` or `x3`"),
            (
                "click \"A\" if exist",
                "1: only `if exists` or `if possible`",
            ),
            ("choose \"A\" from \"B\"", "1: write `choose \"Entry\" in"),
            ("read value of \"A\" into $a", "1: write `read inputbox"),
            ("scroll to row \"A\" #7", "1: `#2` counts what can be seen"),
            (
                "scroll to \"A\" in list #2",
                "1: `#2` counts what can be seen",
            ),
            (
                "click \"A\" in \"B\" beside \"C\" in \"D\"",
                "1: only one `in` fits",
            ),
            ("wait 500ms", "1: name an element"),
            ("k a\nasert \"A\"", "2: `asert` is no line"),
            ("fill \"A\" with \"a\\tb\"", "1: a tab would leave"),
            ("wait \"A\"", "1: say for how long at most"),
            ("waitfor not \"A\" if exists", "1: say for how long at most"),
            ("wait \"A\" 5", "1: say for how long at most"),
            ("click \"A\" 5", "1: `5` is not understood"),
            ("click \"A\" 1m 30s", "1: a time is one word"),
            ("wait \"A\" timeout 1m 30s", "1: a time is one word"),
            ("k enter timeout 1m30s", "1: `timeout`, `if exists` and"),
            ("fail", "1: `fail` needs a text"),
            ("capture", "1: write `capture to"),
            ("capture \"A\"", "1: write `capture to"),
            ("capture screen", "1: write `capture to"),
            ("capture to", "1: `to` needs a text"),
            ("capture to \"a.jpg\"", "1: a picture is a PNG"),
            ("capture 1 2 3 to \"a.png\"", "1: a part is x y"),
            ("capture 1 2 0 4 to \"a.png\"", "1: a part is x y"),
            ("capture to \"a.png\" 5", "1: `5` is not understood"),
        ] {
            assert!(
                mistake(script).starts_with(why),
                "{script}: {}",
                mistake(script)
            );
        }
        // What clx itself understands is still its own.
        for line in ["click", "click r x2", "w 1ms", "# if"] {
            assert_eq!(run(table(), line).done, [line], "{line}");
        }
    }

    #[test]
    fn a_stream_keeps_what_was_done_before_a_mistake() {
        let o = play(table(), "k a\nrepeat x\nk b\n", true);
        assert_eq!((o.status, o.done), (64, vec!["k a".to_string()]));
    }

    #[test]
    fn json_with_everything_in_it() {
        use crate::json::Json;
        let json =
            Json::parse(r#" {"a":[1,-2.5e1,true,null,{}],"b":"\u00e9\ud83d\ude00\n\"","c":[]} "#)
                .unwrap();
        assert_eq!(json.get("b").unwrap().text(), Some("é😀\n\""));
        assert_eq!(json.get("c"), Some(&Json::List(vec![])));
        for bad in ["", "{", "[1,]", "{\"a\"}", "\"\\ud83d\"", "1 2", "[1}"] {
            assert_eq!(Json::parse(bad), None, "{bad}");
        }
        assert_eq!(Json::parse(&"[".repeat(100_000)), None);
    }
}
