//! `clx-do`: send lines, print answers, exit.

use crate::{transport, Conn, Endpoint};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Cursor, IsTerminal, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;

const OK: i32 = 0;
const FAILED: i32 = 1;
const NOT_RUNNING: i32 = 2;
/// sysexits' EX_USAGE, so a typo is never mistaken for "clx is not running".
const USAGE: i32 = 64;

fn usage(prog: &str) -> String {
    format!(
        "{prog} — drive the running CapsLockX

usage:
  {prog} <line>...       perform each argument as one effect line
  {prog} -f <file>       perform a file of effect lines
  {prog} -               perform lines from stdin as they arrive (default when piped)
  {prog} cfg mode=human  move and click like a hand from now on; `god`: at once,
                         without any pause; `normal`: back. `cfg` alone tells

effects:
  k enter   k c-c   k \"text\"     tap a key, a combo, or type a string
  m 400 300   m +10 -5           move the pointer: absolute, relative
  click   click r x2   scroll down 3
  drag 10 20 -> 300 20           press, move, release
  md   mu                        button down and up, with some `m` in between
  w 100ms                        wait
  ? pos   ? ping                 pointer position, daemon version
  ? tree                         controls and texts of the front window, as JSON
  ? ocr   ? ocr 0 0 800 600      texts seen in the front window, or in a region

combos: c ctrl, s shift, a alt, w cmd or win, as in `k c-s-t`

exit status: 0 all ok, 1 something failed, 2 clx is not running, 64 bad usage"
    )
}

/// `clx run <file>`: the same as `clx do -f <file>`.
pub fn cli_run(prog: &str, args: &[String]) -> i32 {
    match args {
        [dash] if dash == "-" => cli(prog, args),
        [path] if !path.starts_with('-') => cli(prog, &["-f".into(), path.clone()]),
        _ => {
            eprintln!("usage: {prog} <file>   (`-` for stdin)");
            USAGE
        }
    }
}

/// The whole command line tool. Returns the exit status.
pub fn cli(prog: &str, args: &[String]) -> i32 {
    let source: Box<dyn Read + Send> = match args {
        [flag] if flag == "-h" || flag == "--help" => {
            let _ = writeln!(io::stdout(), "{}", usage(prog));
            return OK;
        }
        [] if io::stdin().is_terminal() => {
            eprintln!("{}", usage(prog));
            return USAGE;
        }
        [] => Box::new(io::stdin()),
        [dash] if dash == "-" => Box::new(io::stdin()),
        [flag, path] if flag == "-f" => match File::open(path) {
            Ok(file) => Box::new(file),
            Err(e) => {
                eprintln!("{prog}: {path}: {e}");
                return FAILED;
            }
        },
        [flag, ..] if flag.starts_with('-') => {
            eprintln!("{}", usage(prog));
            return USAGE;
        }
        lines => {
            // Everything else is one line per argument.
            let one_line = lines[0] == "cfg";
            let mut text = lines.join(if one_line { " " } else { "\n" });
            text.push('\n');
            Box::new(Cursor::new(text))
        }
    };

    let endpoint = match Endpoint::from_env() {
        Ok(endpoint) => endpoint,
        Err(e) => {
            eprintln!("{prog}: {e}");
            return NOT_RUNNING;
        }
    };
    let stream = match transport::connect(&endpoint) {
        Ok(stream) => stream,
        Err(e) if cfg!(windows) && e.kind() == io::ErrorKind::PermissionDenied => {
            eprintln!(
                "{prog}: clx runs as administrator — run this from an administrator terminal"
            );
            return FAILED;
        }
        Err(e) => {
            eprintln!("{prog}: clx is not running, or predates `clx-do` — start it with `clx`");
            eprintln!("{prog}: {}: {e}", endpoint.path.display());
            return NOT_RUNNING;
        }
    };
    match converse(stream, source, &mut io::stdout(), &mut io::stderr(), prog) {
        Ok(true) => OK,
        Ok(false) => FAILED,
        Err(e) => {
            eprintln!("{prog}: {e}");
            FAILED
        }
    }
}

/// Send `source` and report every answer. `true` if every line was performed.
///
/// Sending has its own thread. A long script would otherwise deadlock, with
/// each side blocked writing to a peer that is not reading.
pub(crate) fn converse<S: Conn>(
    stream: S,
    mut source: impl Read + Send + 'static,
    out: &mut impl Write,
    err: &mut impl Write,
    prog: &str,
) -> io::Result<bool> {
    let sent = Arc::new(Sent::default());
    let mut to_server = LineCounter {
        inner: stream.duplicate()?,
        sent: sent.clone(),
        mid_line: false,
    };
    thread::Builder::new().spawn(move || {
        let done = io::copy(&mut source, &mut to_server).is_ok();
        if to_server.mid_line {
            to_server.sent.lines.fetch_add(1, Ordering::SeqCst);
        }
        // Before the shutdown, which is what lets the server finish.
        to_server.sent.all.store(done, Ordering::SeqCst);
        let _ = to_server.inner.finish_writing();
    })?;

    let mut answered = 0;
    let mut all_ok = true;
    for answer in BufReader::new(stream).lines() {
        let Ok(answer) = answer else { break };
        answered += 1;
        if let Some(data) = answer.strip_prefix("ok ") {
            writeln!(out, "{data}")?;
        } else if answer != "ok" {
            all_ok = false;
            let reason = answer.strip_prefix("err ").unwrap_or(&answer);
            writeln!(err, "{prog}: line {answered}: {reason}")?;
        }
    }

    if !sent.all.load(Ordering::SeqCst) || answered < sent.lines.load(Ordering::SeqCst) {
        writeln!(
            err,
            "{prog}: connection ended after {answered} answered lines"
        )?;
        all_ok = false;
    }
    Ok(all_ok)
}

#[derive(Default)]
struct Sent {
    lines: AtomicUsize,
    /// The source was read and sent to its end.
    all: AtomicBool,
}

struct LineCounter<W> {
    inner: W,
    sent: Arc<Sent>,
    mid_line: bool,
}

impl<W: Write> Write for LineCounter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        let newlines = buf[..n].iter().filter(|b| **b == b'\n').count();
        self.sent.lines.fetch_add(newlines, Ordering::SeqCst);
        if n > 0 {
            self.mid_line = buf[n - 1] != b'\n';
        }
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}
