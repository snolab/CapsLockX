//! Time, also in a browser, where the page has the clock.

#[cfg(not(target_arch = "wasm32"))]
pub use std::{thread::sleep, time::Instant};

#[cfg(target_arch = "wasm32")]
pub use crate::web::{sleep, Instant};

/// Milliseconds since 1970, in which clx tells times.
#[cfg(not(target_arch = "wasm32"))]
pub fn now() -> u64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.unwrap_or_default().as_millis() as u64
}

#[cfg(target_arch = "wasm32")]
pub fn now() -> u64 {
    0
}

/// `2026-12-30 14:32:05`, as the clock of this computer has shown that time. Std knows no time
/// zones.
#[cfg(unix)]
pub fn shown(time: u64) -> String {
    use std::ffi::{c_char, c_int, c_long};
    #[repr(C)]
    struct Parts {
        second: c_int,
        minute: c_int,
        hour: c_int,
        day: c_int,
        month: c_int,
        year: c_int,
        rest: [c_int; 3],
        offset: c_long,
        zone: *const c_char,
    }
    extern "C" {
        fn localtime_r(time: *const i64, into: *mut Parts) -> *mut Parts;
    }
    let mut parts = std::mem::MaybeUninit::<Parts>::zeroed();
    let p = unsafe {
        localtime_r(&((time / 1000) as i64), parts.as_mut_ptr());
        parts.assume_init()
    };
    let (year, month) = (p.year + 1900, p.month + 1);
    let (day, hour, minute, second) = (p.day, p.hour, p.minute, p.second);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}")
}

#[cfg(windows)]
pub fn shown(time: u64) -> String {
    #[link(name = "kernel32")]
    extern "system" {
        fn FileTimeToLocalFileTime(time: *const u64, into: *mut u64) -> i32;
        fn FileTimeToSystemTime(time: *const u64, into: *mut [u16; 8]) -> i32;
    }
    /// From 1601, where Windows begins, to 1970.
    const BEFORE: u64 = 11_644_473_600_000;
    let time = (time + BEFORE) * 10_000;
    let (mut local, mut parts) = (0, [0; 8]);
    unsafe {
        FileTimeToLocalFileTime(&time, &mut local);
        FileTimeToSystemTime(&local, &mut parts);
    }
    let [year, month, _, day, hour, minute, second, _] = parts;
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}")
}

#[cfg(target_arch = "wasm32")]
pub fn shown(_time: u64) -> String {
    String::new()
}
