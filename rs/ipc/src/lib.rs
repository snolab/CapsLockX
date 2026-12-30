//! Drive an already-running CapsLockX over a local socket.
//!
//! The client writes effect lines (`k c-c`, `m 400 300`, `w 100ms`, …) and
//! shuts down its write half. The server answers each line with exactly one
//! line, in order, then closes:
//!
//! ```text
//! ok                     done
//! ok <data>              done, and here is the answer
//! err <code>: <reason>   not done, see [`Code`]
//! ```
//!
//! What the lines mean is in [`effect`], for both sides; the daemon supplies a handler
//! that performs them. The crate is std-only so that the client stays small enough to
//! start, act and exit in under 16 ms.
//!
//! | Platform | Transport | Who may connect |
//! |---|---|---|
//! | Unix | Unix socket, `nc -U` works | the user: directory is 0700, socket 0600 |
//! | Windows | TCP on 127.0.0.1 | whoever can read the token in the endpoint file: the user, or only administrators when clx is elevated |

mod answers;
pub mod base64;
mod client;
mod clock;
mod code;
mod compose;
pub mod effect;
mod endpoint;
#[cfg(target_os = "macos")]
mod hud;
#[cfg(windows)]
#[path = "hud_windows.rs"]
mod hud;
mod invite;
mod json;
mod listen;
mod place;
mod repl;
mod run;
mod script;
mod server;
#[cfg(any(not(unix), test))]
mod tcp;
mod time;
#[cfg(unix)]
mod unix;
mod view;
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(windows)]
mod windows;

use client::kept_out;
pub use client::{ask, cli, cli_run, ABOUT};
pub use code::Code;
pub use endpoint::Endpoint;
pub use invite::{clx_do, prompt};
pub use place::clicked_part;
pub use script::Place;
pub use server::{serve, serve_at};
pub use time::{duration, pretty};

#[cfg(not(unix))]
use tcp as transport;
#[cfg(unix)]
use unix as transport;

/// Of the language, as `? caps` tells it. `docs/clx-lang/language.md` defines it. What is right
/// in a version means the same in every later one, so new words make a new number, and a new
/// meaning needs a new word.
pub const LANGUAGE: &str = "1";

use std::io::{self, Read, Write};
use std::time::Duration;

/// What the protocol needs from a connected stream.
pub(crate) trait Conn: Read + Write + Send + Sized + 'static {
    fn duplicate(&self) -> io::Result<Self>;
    /// Tell the peer no more is coming, while still reading its answers.
    fn finish_writing(&self) -> io::Result<()>;
    /// The peer closed the connection, which is more than having finished
    /// writing. `false` where the two look the same. Any thread may ask.
    fn peer_gone(&self) -> bool;
    /// How long a read may take before it is an error. `None`: for ever.
    fn set_patience(&self, limit: Option<Duration>) -> io::Result<()>;
    /// The peer has finished writing, or is gone. Only for the thread that also reads.
    fn peer_finished(&self) -> bool;
}

type Question = Box<dyn Fn() -> bool + Send + Sync>;

/// The other end of a connection, for a handler that works for a long time.
pub struct Peer {
    gone: Question,
    finished: Question,
}

impl Peer {
    /// Reports `gone()` as the state of the client.
    pub fn new(gone: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        let gone = std::sync::Arc::new(gone);
        Self {
            gone: Box::new({
                let gone = gone.clone();
                move || gone()
            }),
            finished: Box::new(move || gone()),
        }
    }

    fn of(stream: impl Conn + Sync) -> Self {
        let stream = std::sync::Arc::new(stream);
        Self {
            gone: Box::new({
                let stream = stream.clone();
                move || stream.peer_gone()
            }),
            finished: Box::new(move || stream.peer_finished()),
        }
    }

    /// Nobody waits for the answer any more. On Windows this is known once the client has ended,
    /// on Linux not at all: there it is `false`, and the end of the connection shows it later.
    pub fn is_gone(&self) -> bool {
        (self.gone)()
    }

    /// No more lines will come. For a client that stays, this is when it leaves. To be
    /// asked by the handler itself, not by another thread.
    pub fn has_finished(&self) -> bool {
        (self.finished)()
    }
}

#[cfg(test)]
mod tests;
