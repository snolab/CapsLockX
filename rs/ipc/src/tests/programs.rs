//! `--json`: what a program gets.

use super::acting::long_list;
use super::scratch;
use super::scripts::{close_buttons, form, item, table, Window, PICTURE};
use crate::client::{answer, as_utf8, is_one_line, Source, Start};
use crate::json::Json;
use crate::script::{Parser, Variables, What, FOR_CLX, STATES, VERBS, WHICH};
use crate::{serve_at, transport::connect, Code, Endpoint};
use std::collections::HashSet;
use std::io::{self, BufReader, Cursor, Read, Write};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[test]
fn a_failure_that_is_allowed_is_told_all_the_same() {
    let text = |o: &Json, key| o.get(key).and_then(Json::text).map(str::to_owned);
    let script = "click \"Gone\" timeout 100ms if exists\nclick \"Memory\" if exists\n\
                  find \"Gone\" if possible";
    for stream in [false, true] {
        let o = play(table(), script, stream);
        assert_eq!(
            (o.status, o.lines()),
            (0, vec![(1, true), (2, true), (3, true)])
        );
        let [gone, clicked, found] = &o.objects[..] else {
            panic!("one for each line")
        };
        assert_eq!(text(gone, "last_error").as_deref(), Some("not_found"));
        assert!(text(gone, "why").unwrap().contains("no \"Gone\""));
        assert_eq!(
            (text(gone, "code"), text(clicked, "last_error")),
            (None, None)
        );
        assert_eq!(found.get("elements"), Some(&Json::List(vec![])));
    }
    // After `resume` a script can ask why the last line failed.
    let o = play(table(), "click \"Gone\"\nresume\nprint $LAST_ERROR", true);
    assert_eq!(o.lines(), [(1, false), (2, true), (3, true)]);
    let out = o.objects[2].get("out");
    assert_eq!(out, Some(&Json::List(vec![Json::Text("not_found".into())])));
}

#[test]
fn finding_tells_how_much_more_there_is() {
    let o = play(long_list(), "find row\nfind \"a\"\nfind \"c\"", false);
    let more = |o: &Json| o.get("out_of_view").and_then(Json::number);
    assert_eq!(
        (more(&o.objects[0]), more(&o.objects[1])),
        (Some(1.0), None)
    );
    assert_eq!((o.status, o.code()), (1, "out_of_view"));
}

/// A clx with this window. After a line that failed it does nothing more on that
/// connection, as the real one after a drag that was cut short.
fn serve(window: Window) -> (Endpoint, Arc<Mutex<Window>>) {
    let endpoint = Endpoint::at(scratch("j"));
    let window = Arc::new(Mutex::new(window));
    let shared = window.clone();
    let session = move |_| {
        let (shared, mut dead) = (shared.clone(), false);
        move |line: &str| {
            if dead && !line.starts_with('?') {
                return Err("stopped before this".into());
            }
            let answer = shared.lock().unwrap().handle(line);
            dead |= answer.is_err();
            answer
        }
    };
    serve_at(&endpoint, session).unwrap();
    (endpoint, window)
}

struct Outcome {
    status: i32,
    text: String,
    /// One for each line of stdout.
    objects: Vec<Json>,
    done: Vec<String>,
}

impl Outcome {
    /// `code` of the last one.
    fn code(&self) -> &str {
        let last = self.objects.last().expect("an object");
        assert_eq!(last.get("ok"), Some(&Json::Bool(false)), "{last:?}");
        assert!(!last.get("why").unwrap().text().unwrap().is_empty());
        last.get("code").unwrap().text().unwrap()
    }

    fn lines(&self) -> Vec<(i32, bool)> {
        let line = |o: &Json| o.get("line").unwrap().number().unwrap() as i32;
        let ok = |o: &Json| o.get("ok") == Some(&Json::Bool(true));
        self.objects.iter().map(|o| (line(o), ok(o))).collect()
    }
}

fn play(window: Window, script: &str, stream: bool) -> Outcome {
    let (endpoint, window) = serve(window);
    let source = match stream {
        true => Source::Stream(Box::new(Cursor::new(script.to_owned()))),
        false => {
            Source::whole(script.as_bytes(), &Variables::new()).unwrap_or_else(|m| panic!("{m:?}"))
        }
    };
    let (to, mut out) = (connect(&endpoint).unwrap(), Vec::new());
    let again = || connect(&endpoint);
    let status = answer(to, Start::default(), source, &mut out, again);
    let out = String::from_utf8(out).unwrap();
    let object = |line: &str| Json::parse(line).unwrap_or_else(|| panic!("not JSON: {line}"));
    let done = std::mem::take(&mut window.lock().unwrap().done);
    let objects: Vec<Json> = out.lines().map(object).collect();
    for object in &objects {
        // Who reads them can count on these.
        assert!(
            object.get("line").and_then(Json::number).is_some(),
            "{object:?}"
        );
        assert!(
            object.get("ms").and_then(Json::number).is_some(),
            "{object:?}"
        );
        assert!(
            matches!(object.get("ok"), Some(Json::Bool(_))),
            "{object:?}"
        );
    }
    Outcome {
        status,
        objects,
        text: out,
        done,
    }
}

fn run(window: Window, script: &str) -> Outcome {
    play(window, script, false)
}

fn texts(list: Option<&Json>) -> Vec<String> {
    let Some(Json::List(list)) = list else {
        panic!("no list: {list:?}");
    };
    let text = |one: &Json| one.text().unwrap().to_owned();
    list.iter().map(text).collect()
}

fn names(object: &Json) -> Vec<String> {
    let Some(Json::List(list)) = object.get("elements") else {
        panic!("no elements: {object:?}");
    };
    let name = |one: &Json| one.get("name").unwrap().text().unwrap().to_owned();
    list.iter().map(name).collect()
}

#[test]
fn a_click_tells_what_was_clicked() {
    let o = run(table(), "# sorts\n\nclick button \"% CPU\"");
    assert_eq!((o.status, o.lines()), (0, vec![(3, true)]));
    let Some(Json::List(elements)) = o.objects[0].get("elements") else {
        panic!("{:?}", o.objects[0]);
    };
    let number = |key| elements[0].get(key).unwrap().number().unwrap();
    assert_eq!((number("x"), number("y")), (50.0, 5.0));
    let frame = [40.0, 0.0, 20.0, 10.0].map(Json::Number).to_vec();
    assert_eq!(elements[0].get("frame"), Some(&Json::List(frame)));
    let text = |key| elements[0].get(key).unwrap().text();
    assert_eq!(
        (text("role"), text("sort")),
        (Some("Button"), Some("descending"))
    );
    assert!(o.objects[0].get("ms").unwrap().number().is_some());
    // Only what there is to say.
    for absent in ["disabled", "value", "nth", "covered"] {
        assert_eq!(elements[0].get(absent), None);
    }
}

#[test]
fn everything_that_gives_something_has_its_field() {
    let script =
        "find\nfind \"Search*\"\nread \"City\" #2 into $x\nprint \"got \" $x\n? pos\n? tree\ncfg";
    let o = run(form(), script);
    assert_eq!(o.status, 0, "{:?}", o.objects.last());
    let [everything, one, read, print, pos, tree, cfg] = &o.objects[..] else {
        panic!("{:?}", o.lines());
    };
    assert_eq!(names(everything), ["City", "Search *", "City"]);
    let text = |of: &Json, key| of.get(key).and_then(Json::text).map(str::to_owned);
    assert_eq!(text(everything, "app").unwrap(), "Demo");
    assert_eq!(text(everything, "window").unwrap(), "Demo – one");
    assert_eq!(
        (names(one), text(one, "app")),
        (vec!["Search *".into()], None)
    );
    assert_eq!(text(read, "value").unwrap(), "old");
    assert_eq!(names(read), ["City"]);
    assert_eq!(texts(print.get("out")), ["got old"]);
    assert_eq!(text(pos, "data").unwrap(), "0 0");
    assert_eq!(text(tree.get("data").unwrap(), "app").unwrap(), "Demo");
    // The window here does not know it, and says so by saying nothing.
    assert_eq!(cfg.get("data"), None);
}

#[test]
fn a_picture_goes_into_a_file() {
    let file = scratch("a.png");
    let name = file.to_str().unwrap();
    std::fs::write(&file, "an older one").unwrap();
    for (what, asks) in [
        ("", "? capture"),
        ("screen", "? capture screen"),
        ("1 -2 3 4", "? capture 1 -2 3 4"),
        ("button \"% CPU\"", "? capture window 40 0 20 10"),
    ] {
        let o = run(table(), &format!("capture {what} to \"{name}\""));
        assert_eq!((o.status, &o.done[..]), (0, &[asks.to_owned()][..]));
        let text = |key| o.objects[0].get(key).and_then(Json::text);
        assert_eq!((text("app"), text("window")), (Some("Demo"), Some("One")));
        assert_eq!(text("file"), file.to_str());
        let frame = [5.0, -7.0, 3.0, 2.0].map(Json::Number).to_vec();
        assert_eq!(o.objects[0].get("frame"), Some(&Json::List(frame)));
        assert_eq!(o.objects[0].get("elements").is_some(), what.contains("CPU"));
        assert_eq!(std::fs::read(&file).unwrap(), PICTURE);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "only for the user");
        }
    }
    // The parts of a name, and nothing left behind.
    let folder = file.parent().unwrap().display();
    let script = format!("let $n = \"2\"\ncapture to \"{folder}/b\" $n \".png\"");
    assert_eq!(run(table(), &script).status, 0);
    let mut there: Vec<_> = std::fs::read_dir(file.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    there.sort();
    assert_eq!(there, ["a.png", "b2.png"]);
}

#[test]
fn no_picture_and_why() {
    let file = scratch("a.png");
    let old = || Window {
        old: true,
        ..table()
    };
    let name = file.to_str().unwrap();
    let o = run(old(), &format!("capture to \"{name}\""));
    assert_eq!((o.code(), o.status), ("not_supported", 1));
    let o = run(table(), &format!("capture to \"{name}/no/a.png\""));
    assert_eq!((o.code(), o.status), ("failed", 1));
    // Outside of the line itself `\t` is a tab.
    for wrong in ["a.jpg", r"C:\temp\new.png"] {
        let o = run(table(), &format!("let $a = \"{wrong}\"\ncapture to $a"));
        assert_eq!((o.code(), o.done.len()), ("bad_line", 0), "{wrong}");
    }
    let o = run(table(), "capture \"Nowhere\" to \"a.png\"");
    assert_eq!((o.code(), o.done.len()), ("not_found", 0));
    assert_eq!(
        std::fs::read_dir(file.parent().unwrap()).unwrap().count(),
        0
    );
}

/// As people write them on Windows.
#[test]
fn a_backslash_in_the_name_of_a_file_is_only_itself() {
    let known = Variables::default();
    let of = |line: &str| {
        let step = Parser::knowing(&known).feed(line.as_bytes()).ok().flatten();
        match step.expect(line).what {
            What::Capture(_, file) => file.with(&known).unwrap(),
            _ => panic!("{line}"),
        }
    };
    for name in [
        r"C:\temp\new.png",
        r"\\server\notes\a.png",
        r"C:\\temp\\a.png",
        "it's.png",
    ] {
        assert_eq!(of(&format!("capture to \"{name}\"")), name);
    }
    assert_eq!(
        of(r#"capture to 'C:\temp\a "b".png'"#),
        r#"C:\temp\a "b".png"#
    );
    assert_eq!(of(r#"capture to 'it\'s.png'"#), "it's.png");
}

#[test]
fn a_block_is_one_statement() {
    let script = "repeat 2\n  print \"a\"\n  find \"Memory\"\nend\nk a";
    let o = run(table(), script);
    assert_eq!((o.status, o.lines()), (0, vec![(4, true), (5, true)]));
    let out = texts(o.objects[0].get("out"));
    assert_eq!(out[..2], ["a", "Button \"Memory\"  at 110 5"]);
    assert_eq!((out.len(), o.objects[0].get("elements")), (4, None));
    // A failure within it tells where.
    let o = run(
        table(),
        "if app \"Demo\"\n  print \"a\"\n  click \"none\"\nend\nk a",
    );
    assert_eq!(
        (o.status, o.lines(), o.code()),
        (1, vec![(4, false)], "not_found")
    );
    assert_eq!(o.objects[0].get("at"), Some(&Json::Number(3.0)));
    assert_eq!(texts(o.objects[0].get("out")), ["a"]);
    assert_eq!(o.done.len(), 0);
}

#[test]
fn the_first_failure_ends_a_script_also_for_plain_lines() {
    let o = run(table(), "k a\nk f9\nk b");
    assert_eq!((o.status, o.lines()), (1, vec![(1, true), (2, false)]));
    assert_eq!(
        (o.code(), &o.done[..]),
        ("failed", &["k a".to_string()][..])
    );
}

#[test]
fn all_that_was_clicked_before_a_failure() {
    let mut window = close_buttons();
    window.on_click = Some(|items, _, _| items.truncate(1));
    let o = run(window, "click all button \"Close\"");
    assert_eq!((o.status, o.code()), (1, "not_found"));
    assert_eq!(names(&o.objects[0]), ["Close"]);
}

#[test]
fn every_failure_has_its_code() {
    let cut = || Window {
        more: r#","states":true,"truncated":true"#,
        ..table()
    };
    let says = |error| Window {
        error: Some(error),
        ..table()
    };
    let one = |more| Window::of(vec![("TextField", "City".into(), 0, 0, more)]);
    let astray = Window {
        astray: 40,
        ..table()
    };
    let old = Window {
        old: true,
        ..table()
    };
    let read_off = "not_allowed: reading the screen is off";
    let cases = [
        (table(), "click \"none\"", "not_found", None, 1),
        (close_buttons(), "click \"Close\"", "ambiguous", None, 1),
        (cut(), "click \"none\"", "unclear", None, 1),
        (cut(), "click first \"Memory\"", "unclear", None, 1),
        (
            table(),
            "wait \"none\" 100ms",
            "timeout",
            Some("not_found"),
            3,
        ),
        (
            table(),
            "wait not \"Memory\" 100ms",
            "timeout",
            Some("not_true"),
            3,
        ),
        (
            close_buttons(),
            "click \"Close\" 100ms",
            "timeout",
            Some("ambiguous"),
            3,
        ),
        (
            table(),
            "repeat 2 until \"none\"\nend",
            "timeout",
            Some("not_found"),
            3,
        ),
        (table(), "assert \"none\"", "not_found", None, 1),
        (table(), "assert not \"Memory\"", "not_true", None, 1),
        (table(), "assert app \"Other\"", "not_found", None, 1),
        (table(), "assert not app \"Demo\"", "not_true", None, 1),
        (table(), "assert \"Memory\" on", "not_supported", None, 1),
        (
            says("bad_line: what is that"),
            "find button #1",
            "bad_line",
            None,
            64,
        ),
        // Only a newer one can tell what is out of view.
        (
            says("bad_line: what is that"),
            "find",
            "not_supported",
            None,
            1,
        ),
        (
            one(r#","enabled":false"#),
            "click \"City\"",
            "disabled",
            None,
            1,
        ),
        (
            one(r#","covered":true"#),
            "click \"City\"",
            "covered",
            None,
            1,
        ),
        (
            one(r#","secret":true"#),
            "fill \"City\" with \"a\"",
            "refused",
            None,
            1,
        ),
        (
            one(r#","secret":true"#),
            "read \"City\" into $x",
            "refused",
            None,
            1,
        ),
        (one(""), "fill \"City\" with \"a\\nb\"", "refused", None, 1),
        (one(""), "fill \"City\" with \"a\"", "no_effect", None, 1),
        (astray, "click \"Memory\"", "interrupted", None, 1),
        (old, "mode=human", "not_supported", None, 1),
        (table(), "fail \"no\"", "failed", None, 1),
        (says(read_off), "find", "not_allowed", None, 1),
        // No use to wait for that.
        (says(read_off), "wait \"none\" 30s", "not_allowed", None, 1),
        (
            says("no_window: nothing there"),
            "find",
            "no_window",
            None,
            1,
        ),
        // As an older clx says it, which has no codes.
        (
            says("no application is in front"),
            "find",
            "no_window",
            None,
            1,
        ),
        (says("something else"), "find", "failed", None, 1),
        (says("odd_word: something"), "find", "failed", None, 1),
    ];
    for (window, script, code, cause, status) in cases {
        let o = run(window, script);
        assert_eq!((o.code(), o.status), (code, status), "{script}");
        let found = o.objects[0].get("cause").and_then(Json::text);
        assert_eq!(found, cause, "{script}");
    }
}

/// Lines that come only when the test sends them, and objects that it waits for.
struct Lines(Receiver<String>, Cursor<Vec<u8>>);
struct Objects(Sender<String>, Vec<u8>);

impl Read for Lines {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        loop {
            let count = self.1.read(to)?;
            if count > 0 {
                return Ok(count);
            }
            match self.0.recv() {
                Ok(text) => self.1 = Cursor::new(text.into_bytes()),
                Err(_) => return Ok(0),
            }
        }
    }
}

impl Write for Objects {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.1.extend(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        let text = String::from_utf8(std::mem::take(&mut self.1)).unwrap();
        self.0.send(text).map_err(io::Error::other)
    }
}

/// A program at the other end of `clx-do --json -`, one line and one object at a time.
fn in_turn(window: Window, talk: impl FnOnce(&mut dyn FnMut(&str) -> Json)) -> i32 {
    let (endpoint, _window) = serve(window);
    let ((say, said), (tell, told)) = (channel(), channel());
    let to = connect(&endpoint).unwrap();
    let client = std::thread::spawn(move || {
        let input = BufReader::new(Lines(said, Cursor::default()));
        let source = Source::Stream(Box::new(input));
        let mut out = Objects(tell, Vec::new());
        answer(to, Start::default(), source, &mut out, || {
            connect(&endpoint)
        })
    });
    talk(&mut |line| {
        say.send(format!("{line}\n")).unwrap();
        // Never without a limit: an answer that is missing must fail the test, not hang it.
        let text = told.recv_timeout(Duration::from_secs(20));
        let text = text.unwrap_or_else(|_| panic!("no answer to {line}"));
        assert_eq!(text.matches('\n').count(), 1, "{line}: {text}");
        Json::parse(text.trim_end()).unwrap_or_else(|| panic!("not JSON: {text}"))
    });
    drop(say);
    client.join().unwrap()
}

fn is(object: &Json, line: usize, code: &str) {
    assert_eq!(object.get("line"), Some(&Json::Number(line as f64)));
    let found = object.get("code").and_then(Json::text);
    assert_eq!(found.unwrap_or("ok"), code, "{object:?}");
    assert_eq!(object.get("ok"), Some(&Json::Bool(code == "ok")));
}

#[test]
fn a_program_writes_a_line_and_reads_an_object() {
    let status = in_turn(table(), |ask| {
        let lines = [
            "find \"Memory\"",
            "",
            "# a note",
            "k a",
            "if \"Memory\"",
            "  # another",
            "  print \"there\"",
            "end",
            "? pos",
            "mode=human",
        ];
        for line in 1..=200 {
            let text = lines[(line - 1) % lines.len()];
            let object = ask(text);
            is(&object, line, "ok");
            let open = ["if \"Memory\"", "  # another", "  print \"there\""].contains(&text);
            assert_eq!(object.get("open").is_some(), open, "{text}");
            assert_eq!(object.get("out").is_some(), text == "end", "{text}");
        }
    });
    assert_eq!(status, 0);
}

#[test]
fn after_a_failure_nothing_is_done_until_resume() {
    let status = in_turn(table(), |ask| {
        is(&ask("click \"none\""), 1, "not_found");
        for (line, text) in ["k a", "asdf", "end", "find"].iter().enumerate() {
            is(&ask(text), line + 2, "skipped");
        }
        // Does nothing anyway.
        is(&ask("# note"), 6, "ok");
        is(&ask("resume"), 7, "ok");
        // clx would do nothing more on the connection where it failed.
        is(&ask("k a"), 8, "ok");
        is(&ask("k f9"), 9, "failed");
        is(&ask("k a"), 10, "skipped");
        is(&ask("resume"), 11, "ok");
        is(&ask("resume"), 12, "ok");
        is(&ask("k a"), 13, "ok");
    });
    assert_eq!(status, 1, "that of the first failure");
}

#[test]
fn a_mistake_costs_the_whole_block() {
    let status = in_turn(table(), |ask| {
        is(&ask("repeat 3"), 1, "ok");
        is(&ask("clik \"Memory\""), 2, "bad_line");
        is(&ask("k a"), 3, "skipped");
        is(&ask("end"), 4, "skipped");
        is(&ask("resume"), 5, "ok");
        is(&ask("end"), 6, "bad_line");
        is(&ask("resume"), 7, "ok");
        // Changed its mind.
        is(&ask("repeat 3"), 8, "ok");
        is(&ask("resume"), 9, "ok");
        is(&ask("print $x"), 10, "bad_line");
        is(&ask("let $x = \"a\""), 11, "skipped");
        is(&ask("resume"), 12, "ok");
        is(&ask("print $x"), 13, "bad_line");
    });
    assert_eq!(status, 64);
    // One more than there are lines, or nobody would say that nothing was done.
    let o = play(table(), "k a\nrepeat 2\nk b\n", true);
    assert_eq!((o.code(), o.status, o.objects.len()), ("bad_line", 64, 4));
    assert_eq!(o.done, ["k a"]);
}

#[test]
fn a_mode_holds_after_resume() {
    let o = play(table(), "mode=human\nk f9\nresume\n? mode", true);
    let last = o.objects.last().unwrap();
    assert_eq!(last.get("data").unwrap().text(), Some("human"));
}

#[test]
fn clx_can_end_and_come_back() {
    let endpoint = Endpoint::at(scratch("j"));
    let session = |_| {
        |line: &str| {
            assert_ne!(line, "k f12");
            Ok(None)
        }
    };
    serve_at(&endpoint, session).unwrap();
    let script = "k a\nk f12\nk b\nresume\nresume\nk c";
    let source = Source::Stream(Box::new(Cursor::new(script.to_owned())));
    let (to, mut out, mut tries) = (connect(&endpoint).unwrap(), Vec::new(), 0);
    let status = answer(to, Start::default(), source, &mut out, || {
        tries += 1;
        match tries < 3 {
            true => Err(io::ErrorKind::ConnectionRefused.into()),
            false => connect(&endpoint),
        }
    });
    let out = String::from_utf8(out).unwrap();
    let codes: Vec<_> = out
        .lines()
        .map(|line| {
            let object = Json::parse(line).unwrap();
            let code = object.get("code").and_then(Json::text);
            code.unwrap_or("ok").to_owned()
        })
        .collect();
    assert_eq!(codes, ["ok", "lost", "skipped", "not_running", "ok", "ok"]);
    assert_eq!(status, 1);
}

#[test]
fn an_object_is_one_line_for_every_reader() {
    let mut window = Window::of(vec![item("Text", "a\u{2028}b\u{85}", 0, 0)]);
    window.more = r#","states":true"#;
    let o = run(window, "? tree\nfind");
    assert_eq!(o.status, 0);
    assert!(!o.text.contains(['\u{2028}', '\u{85}']), "{}", o.text);
    let Some(Json::List(items)) = o.objects[0].get("data").unwrap().get("items") else {
        panic!("{}", o.text);
    };
    let text = items[0].get("text").and_then(Json::text);
    assert_eq!(text, Some("a\u{2028}b\u{85}"));
}

#[test]
fn a_file_from_powershell_is_understood() {
    let text = "print \"茶 😀\"\r\n";
    let units: Vec<u16> = format!("\u{feff}{text}").encode_utf16().collect();
    let file: Vec<u8> = units.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    assert_eq!(as_utf8(file), text.as_bytes());
    assert_eq!(as_utf8(text.into()), text.as_bytes());
}

#[test]
fn any_text_comes_through() {
    let odd = "a \"b\" \\ \t \u{1}\u{2028}é😀";
    let o = run(table(), "print \"a \\\"b\\\" \\\\ \\t \u{1}\u{2028}é😀\"");
    assert_eq!(texts(o.objects[0].get("out")), [odd]);
    let mut window = Window::of(vec![item("Button", "Say \\\"hi\\\"\\n", 0, 0)]);
    window.more = r#","states":true"#;
    assert_eq!(
        names(&run(window, "find button").objects[0]),
        ["Say \"hi\"\n"]
    );
}

// ── What the texts say ───────────────────────────────────────────────────────

const HELP: &str = include_str!("../help.txt");
const SKILL: &str = include_str!("../skill.md");
const LANGUAGE: &str = include_str!("../../../../docs/clx-lang/language.md");

fn understood(script: &str, from: &str) {
    if let Err(mistake) = Source::whole(script.as_bytes(), &Variables::new()) {
        panic!("{from}: {}: {}", mistake.text, mistake.why);
    }
}

/// The lines in `clx-do 'line' 'line'`, as a shell takes them.
fn arguments(command: &str) -> Vec<String> {
    let (mut found, mut rest) = (Vec::new(), command);
    while let Some((_, after)) = rest.split_once('\'') {
        let Some((line, more)) = after.split_once('\'') else {
            break;
        };
        found.push(line.to_owned());
        rest = more;
    }
    found
}

#[test]
fn every_command_in_the_texts_is_understood() {
    let mut seen = 0;
    for text in [HELP, SKILL, LANGUAGE, crate::ABOUT] {
        for command in text.lines().filter(|line| line.contains("clx-do ")) {
            // The way to write it on Windows can stand next to it.
            let command = command.split("clx-do ").nth(1).unwrap();
            let command = command.trim_start_matches("--json ");
            // Of the two ways to quote, this is the one for sh.
            if !command.starts_with('\'') || command.contains("'LINE'") {
                continue;
            }
            understood(&arguments(command).join("\n"), command);
            seen += 1;
        }
    }
    assert!(seen > 6, "{seen}");
}

#[test]
fn every_script_in_the_texts_is_understood() {
    for (text, from) in [(LANGUAGE, "language.md"), (SKILL, "skill.md")] {
        let scripts: Vec<_> = text.split("```clx\n").skip(1).collect();
        assert!(!scripts.is_empty(), "{from}");
        for script in scripts {
            understood(script.split("```").next().unwrap(), from);
        }
    }
}

/// The lines in the help, with something in the place of what is in capitals.
#[test]
fn every_line_of_the_help_is_understood() {
    let between = |from: &str, to: &str| {
        let (_, after) = HELP.split_once(from).unwrap_or_else(|| panic!("no {from}"));
        after.split_once(to).unwrap_or_else(|| panic!("no {to}")).0
    };
    let lines = between("lines that look at the window:\n", "\n  and at the end")
        .lines()
        .chain(between("wherever the focus is:\n", "\n\n").lines())
        .chain(between("something to say:\n", "\n\n").lines());
    let mut seen = 0;
    for line in lines.filter(|line| !line.starts_with("   ")) {
        // Two of them can stand side by side, and what they do comes last.
        let columns = line.trim().split("   ").map(str::trim);
        let mut columns: Vec<_> = columns.filter(|column| !column.is_empty()).collect();
        if line.len() > 37 {
            columns.pop();
        }
        for shape in columns {
            let words = shape.replace("ELEMENT", "\"Save\"");
            let words = words.replace("CONDITION", "\"Save\"");
            let first = |word: &str| word.split('|').next().unwrap().to_owned();
            let whole: Vec<_> = words.split(' ').map(first).collect();
            let whole = whole.join(" ").replace(['[', ']'], "");
            let begins = whole.starts_with("if ") || whole.starts_with("repeat ");
            let script = format!(
                "let $name = \"\"\n{whole}{}",
                ["", "\nend"][usize::from(begins)]
            );
            understood(&script, line);
            seen += 1;
        }
    }
    assert!(seen > 25, "{seen}");
}

#[test]
fn the_texts_know_every_code_and_every_word() {
    for code in Code::ALL {
        let word = format!("`{}`", code.word());
        for (text, name) in [(LANGUAGE, "language.md"), (SKILL, "skill.md")] {
            assert!(text.contains(&word), "{name} lacks {word}");
        }
        assert_eq!(
            Code::split(&code.because("so: it is")),
            (*code, "so: it is")
        );
    }
    let words = |text: &'static str| -> HashSet<&'static str> {
        text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .collect()
    };
    let states = STATES.iter().map(|(word, _)| *word);
    let which = WHICH.iter().map(|(word, _)| *word);
    let all: Vec<_> = (FOR_CLX.into_iter().chain(VERBS))
        .chain(states)
        .chain(which)
        .chain(["value", "beside", "in", "timeout", "exists", "possible"])
        .collect();
    let (help, language) = (words(HELP), words(LANGUAGE));
    for word in all {
        assert!(language.contains(word), "language.md lacks {word}");
        // Two words for the same are only in the page.
        let is_other = matches!(word, "uniq" | "waitfor");
        assert!(is_other || help.contains(word), "help.txt lacks {word}");
    }
    let promised = format!("\nThis is version {}.", crate::LANGUAGE);
    assert!(
        LANGUAGE.contains(&promised),
        "language.md is of another version"
    );
}

#[test]
fn a_word_of_another_tool_gets_the_right_one() {
    for (line, right) in [
        ("press enter", "k enter"),
        ("sleep 1", "w 500ms"),
        ("wf \"Done\" 5s", "wait text \"Done\" 5s"),
        ("snapshot", "`find`"),
        ("resume", "--json -"),
        ("Tap a", "k enter"),
    ] {
        let Err(mistake) = Source::whole(line.as_bytes(), &Variables::new()) else {
            panic!("understood: {line}");
        };
        assert!(mistake.why.contains(right), "{line}: {}", mistake.why);
    }
}

/// What clx performs is checked too, before the first line.
#[test]
fn a_wrong_key_or_point_is_found_before_anything_is_done() {
    for line in [
        "k ctrl+c",
        "k \"C:\\dir\"",
        "m 400",
        "click 400 300",
        "w 1m 30s",
        "scroll down 3 lines",
        "drag 1 2 -> 3",
        "? trees",
        "cfg mode=fast",
    ] {
        let script = format!("k a\nif window \"Tea\"\n  {line}\nend");
        let Err(mistake) = Source::whole(script.as_bytes(), &Variables::new()) else {
            panic!("understood: {line}");
        };
        assert_eq!(mistake.line, 3, "{line}");
    }
    let right = "k \"\nk '\nk c-\"\nk $\nk c--\nm +300 0\ndrag cur -> cur +9 0 r\n? ocr 0 0 9 9\n# k ctrl+c";
    assert!(Source::whole(right.as_bytes(), &Variables::new()).is_ok());
}

/// A shell takes the quotes away, and what is left are several arguments.
#[test]
fn a_line_without_quotes_is_noticed() {
    for (first, second) in [
        ("click", "button"),
        ("click", "#2"),
        ("find", "all"),
        ("find", "button"),
        ("open", "app"),
        ("k", "enter"),
    ] {
        assert!(is_one_line(first, second), "{first} {second}");
    }
    for (first, second) in [
        ("click", "find"),
        ("find", "click button \"Save\""),
        ("mode=human", "kbd=laptop"),
        ("m 400 300", "click"),
        ("k enter", "commit"),
        ("? pos", "?"),
    ] {
        assert!(!is_one_line(first, second), "{first} {second}");
    }
}
