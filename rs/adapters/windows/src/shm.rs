/// Shared memory IPC – publishes CLX mode state so AHK extensions can read it.
///
/// Layout (256 bytes, named "CapsLockX_SharedState"):
///   0x00  u32  version   (always 1)
///   0x04  u32  mode      (bitmask: CM_FN=1, CM_CLX=2)
///   0x08  u32  rust_pid
///   0x0C  u32  reserved
///   0x10  u32  ahk_pid   (set by write_ahk_pid after spawning AHK)
///   0x14  [u8; 236] reserved
use std::ptr;

use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_TIMEOUT};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_ALL_ACCESS,
    FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READWRITE,
};
use windows::Win32::System::Threading::{
    CreateEventW, OpenEventW, OpenProcess, SetEvent, TerminateProcess, WaitForSingleObject,
    EVENT_MODIFY_STATE, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};

// Not in the `windows` crate: it is documented as internal, but it is the only
// way to freeze a process whose threads will not finish terminating. See
// `unstick_others`.
#[link(name = "ntdll")]
extern "system" {
    fn NtSuspendProcess(process: HANDLE) -> i32;
}

const SHM_SIZE: u32 = 256;
const VERSION: u32 = 1;

pub struct SharedState {
    handle: HANDLE,
    ptr: *mut u8,
}

// Safety: the pointer targets a page-aligned shared mapping. Fields written
// after construction (mode, ahk_pid) are written through AtomicU32 — both the
// hook thread and the ticker publish the mode, so plain writes would race.
// Offsets 4 and 0x10 are 4-byte aligned, as AtomicU32 requires.
unsafe impl Send for SharedState {}
unsafe impl Sync for SharedState {}

impl SharedState {
    /// Kill every other `clx.exe` instance on the system, plus any
    /// orphaned AHK child whose pid is recorded in the previous shared
    /// memory header. Strategy:
    ///   1. Signal the named `CapsLockX_Quit` event once — every previous
    ///      instance that's listening will call `app.exit()` cleanly.
    ///   2. Enumerate `clx.exe` processes via Toolhelp32, skipping our
    ///      own pid. For each: wait briefly for graceful exit, then
    ///      `TerminateProcess` as fallback.
    /// This catches multi-instance / orphan / crashed-prior-state cases
    /// that the old shm-pid lookup couldn't see.
    /// Returns `true` if at least one previous instance could not be opened
    /// for termination (typically: it's elevated and we're not). The caller
    /// should relaunch self elevated and retry.
    pub fn kill_previous() -> bool {
        let mut needs_elevation = false;
        crate::hook::debug_log(&format!(
            "[CLX] kill_previous: scanning for old clx.exe (self_pid={})",
            std::process::id()
        ));
        unsafe {
            // ── Step 0: kill any orphaned AHK child recorded in shm ────
            if let Ok(handle) =
                OpenFileMappingW(FILE_MAP_READ.0, false, w!("CapsLockX_SharedState"))
            {
                let view = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, SHM_SIZE as usize);
                if !view.Value.is_null() {
                    let ahk_pid =
                        ptr::read_volatile((view.Value as *const u8).add(0x10) as *const u32);
                    let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: view.Value });
                    if ahk_pid != 0 {
                        if let Ok(ahk_proc) = OpenProcess(PROCESS_TERMINATE, false, ahk_pid) {
                            crate::hook::debug_log(&format!(
                                "[CLX] killing previous AHK child (pid={ahk_pid})"
                            ));
                            let _ = TerminateProcess(ahk_proc, 1);
                            let _ = CloseHandle(ahk_proc);
                        }
                    }
                }
                let _ = CloseHandle(handle);
            }

            // ── Step 1: signal graceful-quit event (wakes all listeners) ─
            if let Ok(evt) = OpenEventW(EVENT_MODIFY_STATE, false, w!("CapsLockX_Quit")) {
                let _ = SetEvent(evt);
                let _ = CloseHandle(evt);
            }

            // ── Step 2: enumerate every clx.exe and kill it ───────────
            let self_pid = std::process::id();
            let snap = match CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
                Ok(h) if h != INVALID_HANDLE_VALUE => h,
                _ => return needs_elevation,
            };

            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };

            let mut victims: Vec<u32> = Vec::new();
            if Process32FirstW(snap, &mut entry).is_ok() {
                loop {
                    let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
                    let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                    // Match clx.exe (the only name we ship now). Legacy
                    // clx-rust.exe is also matched so an old running build
                    // from before the rename still gets cleared on launch.
                    let is_clx = name.eq_ignore_ascii_case("clx.exe")
                        || name.eq_ignore_ascii_case("clx-rust.exe");
                    if is_clx && entry.th32ProcessID != self_pid {
                        victims.push(entry.th32ProcessID);
                    }
                    if Process32NextW(snap, &mut entry).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);

            crate::hook::debug_log(&format!(
                "[CLX] kill_previous: found {} victim(s): {:?}",
                victims.len(),
                victims
            ));

            for pid in victims {
                let proc = match OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) {
                    Ok(h) => h,
                    Err(e) => {
                        // Two very different failures used to be conflated here,
                        // and only one of them means elevation.
                        //
                        // ACCESS_DENIED: the old instance really is elevated and we
                        // are not, so main should relaunch elevated and retry.
                        //
                        // Anything else, in practice INVALID_PARAMETER: the pid no
                        // longer exists. That is now the *normal* case — since the
                        // quit watcher leaves via hard_exit, the previous instance
                        // is usually gone before we get here. Reading that as
                        // "needs elevation" triggered a pointless elevated
                        // relaunch, which is one more instance and one more UAC
                        // prompt for a job that had already succeeded.
                        const E_ACCESS_DENIED: i32 = -2147024891; // 0x80070005
                        if e.code().0 == E_ACCESS_DENIED {
                            crate::hook::debug_log(&format!(
                                "[CLX] cannot open previous pid={pid} ({e:?}) — needs elevation"
                            ));
                            needs_elevation = true;
                        } else {
                            crate::hook::debug_log(&format!(
                                "[CLX] previous pid={pid} already gone ({e:?})"
                            ));
                        }
                        continue;
                    }
                };

                // Wait briefly for the SetEvent above to take effect.
                let r = WaitForSingleObject(proc, 1500);
                if r == WAIT_TIMEOUT {
                    crate::hook::debug_log(&format!("[CLX] force-killing previous pid={pid}"));
                    let _ = TerminateProcess(proc, 1);
                    let _ = WaitForSingleObject(proc, 1000);
                } else {
                    crate::hook::debug_log(&format!("[CLX] previous pid={pid} exited gracefully"));
                }
                let _ = CloseHandle(proc);
            }
        }
        needs_elevation
    }

    /// Give the keyboard back when a half-dead clx is holding onto it.
    ///
    /// The bad state is a clx that was terminated from outside — `taskkill`, Task
    /// Manager, anything that is not `request_quit`. Its threads sit in win32k so
    /// it never finishes dying, and if the hook thread is among the survivors it
    /// goes on suppressing Space as a CLX trigger while the rest of the process is
    /// too broken to inject the replacement. The space bar stops working and no
    /// API can remove another process's hook.
    ///
    /// Suspending the corpse does it. A hook whose thread cannot run overruns
    /// `LowLevelHooksTimeout`, Windows stops consulting it, and keys flow again —
    /// verified on a live machine that had seven of these stacked up.
    ///
    /// This is a recovery tool, not a cure, and it exists so the answer to "my
    /// space bar is gone" is one command instead of a reboot. The cure is not
    /// killing clx from outside in the first place; `clx quit` is the way.
    ///
    /// Returns (suspended, unreachable). `unreachable` counts corpses we could not
    /// open, which usually means they were elevated and we are not.
    pub fn unstick_others() -> (usize, usize) {
        // Give anything still healthy the chance to leave properly first; a live
        // instance does not need suspending.
        Self::request_quit();
        std::thread::sleep(std::time::Duration::from_millis(1500));

        let mut suspended = 0;
        let mut unreachable = 0;
        for pid in Self::other_clx_pids() {
            unsafe {
                // 0x0800 = PROCESS_SUSPEND_RESUME.
                match OpenProcess(
                    windows::Win32::System::Threading::PROCESS_ACCESS_RIGHTS(0x0800),
                    false,
                    pid,
                ) {
                    Ok(h) => {
                        let status = NtSuspendProcess(h);
                        let _ = CloseHandle(h);
                        if status >= 0 {
                            println!("clx unstick: suspended stuck instance pid={pid}");
                            suspended += 1;
                        } else {
                            println!("clx unstick: pid={pid} would not suspend (0x{status:08X})");
                            unreachable += 1;
                        }
                    }
                    Err(_) => {
                        println!(
                            "clx unstick: cannot open pid={pid} (elevated? try an admin shell)"
                        );
                        unreachable += 1;
                    }
                }
            }
        }
        (suspended, unreachable)
    }

    /// Every other `clx.exe` pid on the system.
    fn other_clx_pids() -> Vec<u32> {
        let mut pids = Vec::new();
        let self_pid = std::process::id();
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return pids;
            };
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            if Process32FirstW(snap, &mut entry).is_ok() {
                loop {
                    let end = entry
                        .szExeFile
                        .iter()
                        .position(|c| *c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
                    if name.eq_ignore_ascii_case("clx.exe") && entry.th32ProcessID != self_pid {
                        pids.push(entry.th32ProcessID);
                    }
                    if Process32NextW(snap, &mut entry).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snap);
        }
        pids
    }

    /// Create the named quit event. Returns a handle the caller can wait on.
    pub fn create_quit_event() -> Option<HANDLE> {
        unsafe {
            let h = CreateEventW(None, true, false, w!("CapsLockX_Quit")).ok()?;
            // Reset in case a previous instance left it signaled.
            use windows::Win32::System::Threading::ResetEvent;
            let _ = ResetEvent(h);
            Some(h)
        }
    }

    /// Ask a running instance to quit cleanly. `true` if one was listening.
    ///
    /// This is the *only* safe way to stop clx from outside. `taskkill` and
    /// `Process.Kill` terminate it without running `hard_exit`, so its keyboard
    /// hook is never uninstalled — and because its threads are sitting in win32k
    /// the process then refuses to finish dying, leaving an orphaned hook that
    /// still suppresses Space as a CLX trigger and never injects the replacement.
    /// The result is a machine with no working space bar and no way to fix it
    /// short of a reboot. That is not hypothetical; it is why this exists.
    pub fn request_quit() -> bool {
        unsafe {
            match OpenEventW(EVENT_MODIFY_STATE, false, w!("CapsLockX_Quit")) {
                Ok(evt) => {
                    let ok = SetEvent(evt).is_ok();
                    let _ = CloseHandle(evt);
                    ok
                }
                // No event object means no instance is running, which is the
                // outcome the caller wanted anyway.
                Err(_) => false,
            }
        }
    }

    /// Create the named "config changed" event (auto-reset). The main process
    /// waits on this; the out-of-process preferences window signals it via
    /// `signal_config_changed` after writing config.json, so the main process
    /// reloads and applies the new config to the live engine.
    pub fn create_config_changed_event() -> Option<HANDLE> {
        unsafe {
            // auto-reset (manual_reset=false) so each save fires exactly one wake.
            let h = CreateEventW(None, false, false, w!("CapsLockX_ConfigChanged")).ok()?;
            Some(h)
        }
    }

    /// Signal the main process that config.json changed (called from the prefs
    /// subprocess). No-op if the main process isn't running.
    pub fn signal_config_changed() {
        unsafe {
            if let Ok(evt) = OpenEventW(EVENT_MODIFY_STATE, false, w!("CapsLockX_ConfigChanged")) {
                let _ = SetEvent(evt);
                let _ = CloseHandle(evt);
            }
        }
    }

    /// Create the named shared memory region and initialise the header.
    pub fn create() -> Option<Self> {
        unsafe {
            let handle = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                SHM_SIZE,
                w!("CapsLockX_SharedState"),
            )
            .ok()?;

            let view = MapViewOfFile(handle, FILE_MAP_ALL_ACCESS, 0, 0, SHM_SIZE as usize);
            if view.Value.is_null() {
                let _ = CloseHandle(handle);
                return None;
            }

            let p = view.Value as *mut u8;

            // version = 1
            ptr::write_volatile(p as *mut u32, VERSION);
            // mode = 0
            ptr::write_volatile(p.add(4) as *mut u32, 0);
            // rust_pid
            ptr::write_volatile(p.add(8) as *mut u32, std::process::id());

            Some(Self { handle, ptr: p })
        }
    }

    /// Update the mode field (offset 0x04) with a volatile write.
    #[inline]
    pub fn write_mode(&self, mode: u32) {
        unsafe {
            (*(self.ptr.add(4) as *const std::sync::atomic::AtomicU32))
                .store(mode, std::sync::atomic::Ordering::Release);
        }
    }

    /// Store the AHK child PID (offset 0x10) so a future instance can kill it.
    pub fn write_ahk_pid(&self, pid: u32) {
        unsafe {
            (*(self.ptr.add(0x10) as *const std::sync::atomic::AtomicU32))
                .store(pid, std::sync::atomic::Ordering::Release);
        }
    }
}

impl Drop for SharedState {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.ptr as *mut _,
            });
            let _ = CloseHandle(self.handle);
        }
    }
}
