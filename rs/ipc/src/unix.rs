//! Unix socket transport.

use crate::{Conn, Endpoint};
use std::ffi::{c_int, c_void};
use std::fs;
use std::io;
use std::net::Shutdown;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::Duration;

pub(crate) type Stream = UnixStream;

impl Conn for UnixStream {
    fn duplicate(&self) -> io::Result<Self> {
        self.try_clone()
    }
    fn finish_writing(&self) -> io::Result<()> {
        self.shutdown(Shutdown::Write)
    }
    fn peer_gone(&self) -> bool {
        // macOS forgets the peer's address when the peer closes, and not when
        // it only shuts down its write half. Linux never forgets it.
        self.peer_addr().is_err()
    }
    fn set_patience(&self, limit: Option<Duration>) -> io::Result<()> {
        self.set_read_timeout(limit)
    }
    fn peer_finished(&self) -> bool {
        // Std has this for TCP only.
        extern "C" {
            fn recv(socket: c_int, into: *mut c_void, size: usize, how: c_int) -> isize;
        }
        const PEEK: c_int = 0x2;
        const NOW: c_int = if cfg!(target_os = "linux") {
            0x40
        } else {
            0x80
        };
        let mut byte = 0u8;
        let into = std::ptr::addr_of_mut!(byte).cast();
        (unsafe { recv(self.as_raw_fd(), into, 1, PEEK | NOW) }) == 0
    }
}

pub(crate) fn connect(endpoint: &Endpoint) -> io::Result<Stream> {
    UnixStream::connect(&endpoint.path)
}

pub(crate) struct Listener(UnixListener);

impl Listener {
    /// Bind beside the final path and rename over it. The socket is therefore
    /// already 0600 when it becomes visible, a stale one left by a killed
    /// daemon is replaced, and the newest daemon wins.
    pub(crate) fn bind(endpoint: &Endpoint) -> io::Result<Self> {
        let path = &endpoint.path;
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)?;
            if endpoint.owns_dir {
                fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
            }
        }
        // Replace a socket, never somebody's file.
        if let Ok(meta) = fs::symlink_metadata(path) {
            if !meta.file_type().is_socket() {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("{} exists and is not a socket", path.display()),
                ));
            }
        }
        let mut staging = path.clone().into_os_string();
        staging.push(format!(".{}", std::process::id()));
        let _ = fs::remove_file(&staging);
        let listener = UnixListener::bind(&staging)?;
        fs::set_permissions(&staging, fs::Permissions::from_mode(0o600))
            .and_then(|()| fs::rename(&staging, path))
            .inspect_err(|_| {
                let _ = fs::remove_file(&staging);
            })?;
        Ok(Self(listener))
    }

    pub(crate) fn accept(&self) -> io::Result<Stream> {
        self.0.accept().map(|(stream, _)| stream)
    }

    /// File permissions already decided who may connect.
    pub(crate) fn token(&self) -> Option<&str> {
        None
    }
}
