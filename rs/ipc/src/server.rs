//! The daemon's side: accept, read lines, answer each one.

use crate::transport::Listener;
use crate::{Code, Conn, Endpoint, Peer};
use std::io::{self, BufRead, BufReader, Read};
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

/// Longest accepted line. Generous for typed text, but bounded.
pub(crate) const MAX_LINE: usize = 1 << 20;

/// Listen on the default endpoint. See [`serve_at`].
pub fn serve<F, H>(factory: F) -> io::Result<PathBuf>
where
    F: FnMut(Peer) -> H + Send + 'static,
    H: FnMut(&str) -> Result<Option<String>, String> + Send + 'static,
{
    serve_at(&Endpoint::from_env()?, factory)
}

/// Listen on a background thread, and return where.
///
/// `factory` makes one handler per connection, so a handler can keep state for
/// the length of a connection and release it on drop. The drop happens before
/// the client sees the end of the connection. Each connection has its
/// own thread, so a handler may block.
pub fn serve_at<F, H>(endpoint: &Endpoint, mut factory: F) -> io::Result<PathBuf>
where
    F: FnMut(Peer) -> H + Send + 'static,
    H: FnMut(&str) -> Result<Option<String>, String> + Send + 'static,
{
    let listener = Listener::bind(endpoint)?;
    thread::Builder::new()
        .name("clx-ipc".into())
        .spawn(move || loop {
            match listener.accept() {
                Ok(stream) => {
                    let Ok(watched) = stream.duplicate() else {
                        continue;
                    };
                    let handler = factory(Peer::new(move || watched.peer_gone()));
                    let token = listener.token().map(str::to_owned);
                    let _ = thread::Builder::new()
                        .name("clx-ipc-conn".into())
                        .spawn(move || {
                            // Who must say something first gets a moment, not a thread for ever.
                            let limit = token.is_some().then_some(Duration::from_secs(2));
                            let _ = stream
                                .set_patience(limit)
                                .and_then(|()| session(stream, token.as_deref(), handler));
                        });
                }
                // Usually out of file descriptors. Wait rather than spin.
                Err(_) => thread::sleep(Duration::from_millis(100)),
            }
        })?;
    Ok(endpoint.path.clone())
}

/// Serve one connection until the client stops writing or goes away.
pub(crate) fn session<S, H>(stream: S, token: Option<&str>, mut handler: H) -> io::Result<()>
where
    S: Conn,
    H: FnMut(&str) -> Result<Option<String>, String>,
{
    let mut out = stream.duplicate()?;
    let mut input = BufReader::new(stream);
    let mut line = Vec::new();

    if let Some(token) = token {
        read_line(&mut input, &mut line)?;
        if line.strip_prefix(b"auth ") != Some(token.as_bytes()) {
            return out.write_all(b"err no_permission: not authorised, the token is wrong\n");
        }
        input.get_ref().set_patience(None)?;
    }

    while read_line(&mut input, &mut line)? {
        let answer = match std::str::from_utf8(&line) {
            Ok(text) => handler(text),
            Err(_) => {
                // The handler has to know that a line failed, not what was in it.
                let _ = handler("\u{fffd}");
                Err(Code::BadLine.because("line is not UTF-8"))
            }
        };
        // One write per answer: the client may be waiting on this line while
        // the next one sleeps. A failed write means the client is gone, and
        // whatever it had queued should not happen.
        out.write_all(render(answer).as_bytes())?;
    }
    Ok(())
}

/// Read one line without its ending. `false` at end of input.
fn read_line(input: &mut impl BufRead, line: &mut Vec<u8>) -> io::Result<bool> {
    line.clear();
    let n = input
        .by_ref()
        .take(MAX_LINE as u64 + 1)
        .read_until(b'\n', line)?;
    if line.last() == Some(&b'\n') {
        line.pop();
        if line.last() == Some(&b'\r') {
            line.pop();
        }
    } else if n > MAX_LINE {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "line too long"));
    }
    Ok(n > 0)
}

/// An answer is one line whatever the handler put in it.
fn render(answer: Result<Option<String>, String>) -> String {
    let (word, data) = match answer {
        Ok(None) => return "ok\n".into(),
        Ok(Some(data)) => ("ok", data),
        Err(reason) => ("err", reason),
    };
    format!("{word} {}\n", data.replace(['\r', '\n'], " "))
}
