//! Waking up on time.
//!
//! macOS stretches short sleeps to save power: 8 ms became 40 ms in a process
//! with a low priority, which is 25 steps a second. A real-time thread is
//! exempt. Elsewhere this does nothing.

/// While this lives, the current thread sleeps as short as it asks for.
#[must_use = "ends when dropped"]
pub struct OnTime {
    #[cfg(target_os = "macos")]
    changed: bool,
    /// It belongs to its thread.
    _here: std::marker::PhantomData<*const ()>,
}

#[cfg(target_os = "macos")]
mod mach {
    pub const STANDARD: u32 = 1;
    pub const TIME_CONSTRAINT: u32 = 2;

    #[repr(C)]
    pub struct Timebase {
        pub numer: u32,
        pub denom: u32,
    }

    extern "C" {
        pub fn mach_timebase_info(info: *mut Timebase) -> i32;
        pub fn pthread_self() -> *mut std::ffi::c_void;
        pub fn pthread_mach_thread_np(thread: *mut std::ffi::c_void) -> u32;
        pub fn thread_policy_set(thread: u32, flavor: u32, info: *const u32, count: u32) -> i32;
    }
}

impl OnTime {
    #[cfg(target_os = "macos")]
    pub fn start() -> Self {
        let mut base = mach::Timebase { numer: 0, denom: 0 };
        let known = unsafe { mach::mach_timebase_info(&mut base) } == 0 && base.numer != 0;
        let micros = |n: u64| (n * 1000 * base.denom as u64 / base.numer.max(1) as u64) as u32;
        // Period, computation, constraint, preemptible: about 1 ms of work that
        // is wanted within 4 ms, every 8 ms. macOS demotes a thread that takes more.
        let policy = [micros(8000), micros(1000), micros(4000), 1];
        let changed = known
            && unsafe {
                let thread = mach::pthread_mach_thread_np(mach::pthread_self());
                mach::thread_policy_set(thread, mach::TIME_CONSTRAINT, policy.as_ptr(), 4)
            } == 0;
        Self {
            changed,
            _here: std::marker::PhantomData,
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub fn start() -> Self {
        Self {
            _here: std::marker::PhantomData,
        }
    }
}

#[cfg(target_os = "macos")]
impl Drop for OnTime {
    fn drop(&mut self) {
        if self.changed {
            let none = 0;
            unsafe {
                let thread = mach::pthread_mach_thread_np(mach::pthread_self());
                mach::thread_policy_set(thread, mach::STANDARD, &none, 0);
            }
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn a_short_sleep_stays_short() {
        let _on_time = OnTime::start();
        let mut slept: Vec<_> = (0..21)
            .map(|_| {
                let begin = Instant::now();
                std::thread::sleep(Duration::from_millis(8));
                begin.elapsed()
            })
            .collect();
        slept.sort();
        assert!(slept[10] < Duration::from_millis(12), "{slept:?}");
    }
}
