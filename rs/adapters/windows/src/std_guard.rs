//! Make `println!` / `eprintln!` unable to crash or hang clx.
//!
//! clx is often started by something that later goes away: a terminal that is
//! closed, a self-update relaunch, a scheduled task. If stdout/stderr is a pipe
//! and the reader closes it, every `eprintln!` panics ("failed printing to
//! stderr: The pipe is being closed", os error 232) — that has crashed clx. If
//! the reader stops reading instead, the pipe fills and every print *blocks*,
//! wherever it is: inside an engine lock, on the ticker, in a module.
//!
//! There are hundreds of prints across the core, so rather than audit each one
//! this replaces a piped std handle with a pipe clx owns. A reader thread always
//! drains it (so writes never block) into a bounded queue; a writer thread
//! forwards to the original pipe and simply drops output once that fails or
//! the queue is full. Consoles and files are left alone: they neither close
//! under us nor fill up.

use std::sync::mpsc;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{GetFileType, ReadFile, WriteFile, FILE_TYPE_PIPE};
use windows::Win32::System::Console::{
    GetStdHandle, SetStdHandle, STD_ERROR_HANDLE, STD_HANDLE, STD_OUTPUT_HANDLE,
};
use windows::Win32::System::Pipes::CreatePipe;

/// Bytes allowed to wait for a slow reader before output is dropped.
const MAX_QUEUED: usize = 1 << 20;

pub fn install() {
    guard(STD_OUTPUT_HANDLE, "stdout");
    guard(STD_ERROR_HANDLE, "stderr");
}

fn guard(which: STD_HANDLE, name: &'static str) {
    unsafe {
        let Ok(original) = GetStdHandle(which) else {
            return;
        };
        if original.is_invalid() || original.0.is_null() || GetFileType(original) != FILE_TYPE_PIPE
        {
            return;
        }
        let mut read = HANDLE::default();
        let mut write = HANDLE::default();
        if CreatePipe(&mut read, &mut write, None, 64 * 1024).is_err() {
            return;
        }
        if SetStdHandle(which, write).is_err() {
            let _ = CloseHandle(read);
            let _ = CloseHandle(write);
            return;
        }
        // HANDLE is not Send; carry the raw values across.
        let read_raw = read.0 as usize;
        let original_raw = original.0 as usize;
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(256);
        let queued = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let queued_w = queued.clone();

        let _ = std::thread::Builder::new()
            .name(format!("clx-{name}-drain"))
            .spawn(move || {
                let read = HANDLE(read_raw as *mut _);
                let mut buf = vec![0u8; 8192];
                loop {
                    let mut n = 0u32;
                    if ReadFile(read, Some(&mut buf), Some(&mut n), None).is_err() || n == 0 {
                        return;
                    }
                    let len = n as usize;
                    // Never block here: a full queue means the real reader is
                    // stuck, and the bytes are dropped instead.
                    if queued.load(std::sync::atomic::Ordering::Relaxed) + len > MAX_QUEUED {
                        continue;
                    }
                    if tx.try_send(buf[..len].to_vec()).is_ok() {
                        queued.fetch_add(len, std::sync::atomic::Ordering::Relaxed);
                    }
                }
            });
        let _ = std::thread::Builder::new()
            .name(format!("clx-{name}-relay"))
            .spawn(move || {
                let original = HANDLE(original_raw as *mut _);
                let mut alive = true;
                while let Ok(chunk) = rx.recv() {
                    queued_w.fetch_sub(chunk.len(), std::sync::atomic::Ordering::Relaxed);
                    if alive && WriteFile(original, Some(&chunk), None, None).is_err() {
                        // Reader gone (closed pipe): keep draining, stop writing.
                        alive = false;
                    }
                }
            });
    }
}
