//! Where the daemon listens. Client and server must agree without talking.

use std::io;
use std::path::PathBuf;

/// A Unix socket path or, on Windows, the file holding the port and token.
#[derive(Debug, Clone, PartialEq)]
pub struct Endpoint {
    pub path: PathBuf,
    /// The directory is ours alone, so the server may tighten its permissions.
    /// False for a `CLX_IPC` override, which can point anywhere.
    pub owns_dir: bool,
}

impl Endpoint {
    /// Exactly this path, leaving its directory's permissions alone.
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            owns_dir: false,
        }
    }

    pub fn from_env() -> io::Result<Self> {
        Self::resolve(cfg!(windows), |name| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        })
        .ok_or_else(|| {
            let needed = if cfg!(windows) {
                "LOCALAPPDATA"
            } else {
                "HOME"
            };
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("neither CLX_IPC nor {needed} is set"),
            )
        })
    }

    pub(crate) fn resolve(windows: bool, var: impl Fn(&str) -> Option<PathBuf>) -> Option<Self> {
        if let Some(path) = var("CLX_IPC") {
            return Some(Self::at(path));
        }
        let path = if windows {
            var("LOCALAPPDATA")?.join("CapsLockX").join("clx-ipc")
        } else if let Some(runtime) = var("XDG_RUNTIME_DIR") {
            runtime.join("capslockx").join("clx.sock")
        } else {
            var("HOME")?.join(".capslockx").join("clx.sock")
        };
        Some(Self {
            path,
            owns_dir: true,
        })
    }
}
