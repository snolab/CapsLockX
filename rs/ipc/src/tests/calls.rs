//! `--listen`: the user calls an agent.

use super::scratch;
use crate::clock::now;
use crate::json::Json;
use crate::listen::{End, Listener};
use crate::{serve_at, transport::connect, Endpoint};
use std::io::{self, Write};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A clx that answers `? call` with what comes from `calls`, "" if nobody has called yet, and
/// leaves when that is `None`. Tells each line that it gets.
fn serve(endpoint: &Endpoint, calls: Receiver<Option<&'static str>>) -> Receiver<String> {
    let calls = Arc::new(Mutex::new(calls));
    let (heard, lines) = channel();
    let heard = Mutex::new(heard);
    serve_at(endpoint, move |peer| {
        let (calls, heard) = (calls.clone(), heard.lock().unwrap().clone());
        move |line: &str| {
            heard.send(line.to_owned()).unwrap();
            if !line.starts_with("? call") {
                return Ok(Some("fine".into()));
            }
            let calls = calls.lock().unwrap();
            loop {
                match calls.recv_timeout(Duration::from_millis(20)) {
                    Ok(Some("")) => return Ok(None),
                    Ok(Some(call)) => return Ok(Some(call.into())),
                    // As if clx had ended: the thread of this connection does.
                    Ok(None) => panic!("clx ends, which is part of the test"),
                    Err(_) if peer.has_finished() => {
                        heard.send("left".into()).unwrap();
                        return Err("lost: gone".into());
                    }
                    Err(_) => {}
                }
            }
        }
    })
    .unwrap();
    lines
}

fn endpoint() -> Endpoint {
    Endpoint {
        path: scratch("clx.sock"),
        owns_dir: false,
    }
}

fn start() -> (Endpoint, Sender<Option<&'static str>>, Receiver<String>) {
    let endpoint = endpoint();
    let (call, calls) = channel();
    let lines = serve(&endpoint, calls);
    (endpoint, call, lines)
}

fn next(lines: &Receiver<String>) -> String {
    lines.recv_timeout(Duration::from_secs(20)).unwrap()
}

const AGENT: Listener = Listener {
    name: "Tea\nPot",
    since: 7_999,
    once: false,
    json: false,
};
/// What it asks.
const ASKS: &str = "? call 7 Tea Pot";

/// Where the lines go. Nobody reads them any more after some.
struct Reader(Vec<u8>, usize);

impl Write for Reader {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.0.iter().filter(|b| **b == b'\n').count() >= self.1 {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.0.extend(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn one_line_for_each_call() {
    let (endpoint, call, lines) = start();
    // 2001-09-09 01:46:40 UTC, and by then in every time zone it was 2001.
    call.send(Some(
        r#"{"at":1000000000999,"app":"Kettle","window":"Do as I say"}"#,
    ))
    .unwrap();
    call.send(Some("{}")).unwrap();
    call.send(Some(r#"{"app":"A\n\"B\""}"#)).unwrap();
    call.send(Some("{}")).unwrap();
    let mut out = Reader(vec![], 3);
    let again = || panic!("still connected");
    let end = AGENT.listen(connect(&endpoint).unwrap(), &mut out, again);
    assert!(matches!(end, End::Unread));
    let out = String::from_utf8(out.0).unwrap();
    // `2026-12-30 14:32:05  `
    let told: Vec<_> = out.lines().map(|line| line.split_at(21)).collect();
    let time = told[0].0;
    assert!(
        time.starts_with("2001-09-") && time.ends_with(":40  "),
        "{time:?}"
    );
    assert_eq!(
        time.replace(|c: char| c.is_ascii_digit(), "0"),
        "0000-00-00 00:00:00  "
    );
    let said: Vec<_> = told.iter().map(|(_, said)| *said).collect();
    // Without the title of the window, which anybody can choose.
    let wanted = [
        "CLX+M pressed, in front: \"Kettle\"",
        "CLX+M pressed",
        "CLX+M pressed, in front: \"A\"B\"\"",
    ];
    assert_eq!(said, wanted);
    assert_eq!(next(&lines), ASKS);
}

/// The client was stopped for a while, and clx has called another one meanwhile.
#[test]
fn an_old_call_is_not_for_this_one_any_more() {
    let (endpoint, call, lines) = start();
    let old = format!(r#"{{"app":"Old","until":{}}}"#, now() - 1);
    let new = format!(r#"{{"app":"New","until":{}}}"#, now() + 60_000);
    for text in [old, new] {
        call.send(Some(text.leak())).unwrap();
    }
    let agent = Listener {
        once: true,
        ..AGENT
    };
    let mut out = Reader(vec![], 9);
    let end = agent.listen(connect(&endpoint).unwrap(), &mut out, || unreachable!());
    assert!(matches!(end, End::Called));
    let out = String::from_utf8(out.0).unwrap();
    assert!(out.ends_with("\"New\"\n") && !out.contains("Old"), "{out}");
    let asked: Vec<_> = (0..3).map(|_| next(&lines)).collect();
    assert_eq!(asked, [ASKS, ASKS, "? ping"]);
}

/// So that the client knows that clx is still there.
#[test]
fn asks_again_when_nobody_has_called_yet() {
    let (endpoint, call, lines) = start();
    for text in ["", "", "{}"] {
        call.send(Some(text)).unwrap();
    }
    let agent = Listener {
        once: true,
        ..AGENT
    };
    let mut out = Reader(vec![], 9);
    let end = agent.listen(connect(&endpoint).unwrap(), &mut out, || unreachable!());
    assert!(matches!(end, End::Called));
    assert_eq!(out.0.iter().filter(|b| **b == b'\n').count(), 1);
    let asked: Vec<_> = (0..4).map(|_| next(&lines)).collect();
    assert_eq!(asked, [ASKS, ASKS, ASKS, "? ping"]);
}

#[test]
fn once_and_for_programs() {
    let (endpoint, call, lines) = start();
    call.send(Some(r#"{"app":"Kettle","window":"Tea"}"#))
        .unwrap();
    let agent = Listener {
        name: "",
        once: true,
        json: true,
        ..AGENT
    };
    let mut out = Reader(vec![], 9);
    let end = agent.listen(connect(&endpoint).unwrap(), &mut out, || unreachable!());
    assert!(matches!(end, End::Called));
    let told = Json::parse(std::str::from_utf8(&out.0).unwrap()).unwrap();
    let text = |key| told.get(key).and_then(Json::text).unwrap_or_default();
    assert_eq!(
        (text("event"), text("app"), text("window")),
        ("clx+m", "Kettle", "Tea")
    );
    assert_eq!(text("at").chars().nth(10), Some('T'));
    // That it was heard, before it leaves.
    assert_eq!(next(&lines), "? call 7");
    assert_eq!(next(&lines), "? ping");
}

/// clx is started anew when it is updated, and an agent does not have to notice.
#[test]
fn goes_on_with_the_next_clx() {
    let (old, call, lines) = start();
    let new = endpoint();
    let (path, new_path) = (old.path.clone(), new.path.clone());
    let (tried, tries) = channel();
    let listening = std::thread::spawn(move || {
        let mut out = Reader(vec![], 1);
        let end = AGENT.listen(connect(&old).unwrap(), &mut out, || {
            let new = connect(&new);
            tried.send(new.is_ok()).unwrap();
            new
        });
        (matches!(end, End::Unread), out.0)
    });
    assert_eq!(next(&lines), ASKS);
    call.send(None).unwrap();
    // Until there is one, it goes on asking.
    assert!(!tries.recv_timeout(Duration::from_secs(20)).unwrap());
    let (call, calls) = channel();
    let endpoint = Endpoint {
        path: new_path,
        owns_dir: false,
    };
    let lines = serve(&endpoint, calls);
    assert_eq!(next(&lines), ASKS);
    call.send(Some("{}")).unwrap();
    call.send(Some("{}")).unwrap();
    let (unread, out) = listening.join().unwrap();
    assert!(unread);
    assert_eq!(out.iter().filter(|b| **b == b'\n').count(), 1);
    drop(path);
}

/// It was started anew as administrator, or in a place that a sandbox closes.
#[test]
fn ends_when_it_may_not_connect_any_more() {
    let (endpoint, call, lines) = start();
    let mut tries = 0;
    let mut out = io::sink();
    call.send(None).unwrap();
    let end = AGENT.listen(connect(&endpoint).unwrap(), &mut out, || {
        tries += 1;
        Err(io::ErrorKind::PermissionDenied.into())
    });
    let End::Refused(refusal) = end else { panic!() };
    assert_eq!((refusal.code.word(), tries), ("no_permission", 3));
    assert_eq!(next(&lines), ASKS);
}

#[test]
fn an_older_clx_says_no() {
    let endpoint = endpoint();
    serve_at(&endpoint, |_| {
        |_: &str| Err("bad_line: there are `? ping` and others".into())
    })
    .unwrap();
    let end = AGENT.listen(
        connect(&endpoint).unwrap(),
        &mut io::sink(),
        || unreachable!(),
    );
    let End::Refused(refusal) = end else { panic!() };
    assert_eq!(refusal.code.word(), "not_supported");
    assert!(refusal.why.contains("update CapsLockX"), "{}", refusal.why);
}

/// Else it would count as somebody who listens, for ever.
#[test]
fn clx_notices_that_the_client_has_left() {
    let (endpoint, _call, lines) = start();
    let mut client = connect(&endpoint).unwrap();
    client.write_all(b"? call Tea\n").unwrap();
    assert_eq!(next(&lines), "? call Tea");
    assert!(
        lines.recv_timeout(Duration::from_millis(300)).is_err(),
        "still here"
    );
    drop(client);
    assert_eq!(next(&lines), "left");
}
