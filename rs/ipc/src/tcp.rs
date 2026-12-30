//! Loopback TCP transport, for Windows.
//!
//! Any local process, and any web page, can reach a loopback port, so the
//! client proves it can read the user's own endpoint file by sending the token
//! from it before anything else.

use crate::{Conn, Endpoint};
use std::collections::hash_map::RandomState;
use std::fs::{self, File};
use std::hash::{BuildHasher, Hasher};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// One socket, however many have a part in it. `TcpStream::try_clone` makes another one, and on
/// Windows every program gets that which this one starts. So the connection would stay open when
/// this one has ended (rust-lang/rust#70719).
#[derive(Clone)]
pub(crate) struct Stream {
    socket: Arc<TcpStream>,
    /// The program at the other end, if clx knows it.
    #[cfg(windows)]
    client: Option<Arc<crate::windows::Process>>,
}

impl Read for Stream {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        (&*self.socket).read(into)
    }
}

impl Write for Stream {
    fn write(&mut self, from: &[u8]) -> io::Result<usize> {
        (&*self.socket).write(from)
    }
    fn flush(&mut self) -> io::Result<()> {
        (&*self.socket).flush()
    }
}

impl Conn for Stream {
    fn duplicate(&self) -> io::Result<Self> {
        Ok(self.clone())
    }
    fn finish_writing(&self) -> io::Result<()> {
        self.socket.shutdown(Shutdown::Write)
    }
    /// To the socket, one that only has finished writing looks the same.
    fn peer_gone(&self) -> bool {
        #[cfg(windows)]
        return self.client.as_ref().is_some_and(|it| it.has_ended());
        #[cfg(not(windows))]
        false
    }
    fn set_patience(&self, limit: Option<Duration>) -> io::Result<()> {
        self.socket.set_read_timeout(limit)
    }
    fn peer_finished(&self) -> bool {
        // A read does not block now either, which is why only the thread that reads may ask.
        let look = || {
            self.socket.set_nonblocking(true)?;
            let seen = self.socket.peek(&mut [0]);
            self.socket.set_nonblocking(false)?;
            seen
        };
        match look() {
            Ok(count) => count == 0,
            Err(e) => e.kind() != io::ErrorKind::WouldBlock,
        }
    }
}

/// `<port> <token>`
pub(crate) fn parse_endpoint_file(text: &str) -> Option<(u16, &str)> {
    let (port, token) = text.trim().split_once(' ')?;
    Some((port.parse().ok()?, token.trim()))
}

pub(crate) fn connect(endpoint: &Endpoint) -> io::Result<Stream> {
    let text = fs::read_to_string(&endpoint.path)?;
    let (port, token) = parse_endpoint_file(&text).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is not a clx endpoint file", endpoint.path.display()),
        )
    })?;
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    stream.set_nodelay(true)?;
    stream.write_all(format!("auth {token}\n").as_bytes())?;
    Ok(Stream {
        socket: Arc::new(stream),
        #[cfg(windows)]
        client: None,
    })
}

pub(crate) struct Listener {
    listener: TcpListener,
    token: String,
}

impl Listener {
    pub(crate) fn bind(endpoint: &Endpoint) -> io::Result<Self> {
        let path = &endpoint.path;
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::create_dir_all(dir)?;
        }
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let token = new_token();
        let mut staging = path.clone().into_os_string();
        staging.push(format!(".{}", std::process::id()));
        // Renamed into place so a client never reads half a token.
        let line = format!("{} {token}\n", listener.local_addr()?.port());
        create_private(staging.as_ref())?.write_all(line.as_bytes())?;
        fs::rename(&staging, path)?;
        Ok(Self { listener, token })
    }

    pub(crate) fn accept(&self) -> io::Result<Stream> {
        let (stream, _) = self.listener.accept()?;
        stream.set_nodelay(true)?;
        Ok(Stream {
            #[cfg(windows)]
            client: crate::windows::Process::behind(&stream).map(Arc::new),
            socket: Arc::new(stream),
        })
    }

    pub(crate) fn token(&self) -> Option<&str> {
        Some(&self.token)
    }
}

/// A new file for the token. When clx is elevated, only administrators may
/// read it; not knowing whether it is, or failing to restrict it, is an error.
fn create_private(path: &Path) -> io::Result<File> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    #[cfg(windows)]
    if crate::windows::is_elevated()? {
        return crate::windows::create_admin_only(path);
    }
    File::create_new(path)
}

/// 128 bits. `RandomState` is keyed from the OS random source; std has no
/// other door to it.
fn new_token() -> String {
    let word = || RandomState::new().build_hasher().finish();
    format!("{:016x}{:016x}", word(), word())
}
