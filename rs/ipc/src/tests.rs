use crate::client::converse;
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
fn scratch(name: &str) -> PathBuf {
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
        "bad" => Err("no such thing".into()),
        _ => Ok(None),
    }
}

fn talk<S: crate::Conn>(stream: S, input: &str) -> (bool, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let source = Cursor::new(input.to_owned());
    let ok = converse(stream, source, &mut out, &mut err, "t").unwrap();
    (
        ok,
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
        assert_eq!(reply, "err not authorised\n");
    });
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
        let (ok, out, err) = talk(unix::connect(&endpoint).unwrap(), "? ping\nbad\ntwo\n");
        assert!(!ok);
        assert_eq!(out, "pong\na b\n");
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
            "ok pong\nok\nerr line is not UTF-8\nerr no such thing\n"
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
                assert_ne!(line, "die");
                Ok(None)
            }
        })
        .unwrap();
        let (ok, _, err) = talk(unix::connect(&endpoint).unwrap(), "a\ndie\nb\n");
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
        let (_, out, _) = talk(unix::connect(&endpoint).unwrap(), "x\n");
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
