/// WinPlatform – implements the `Platform` trait using Win32 APIs.
///
/// Keyboard / mouse output: SendInput (tagged with CLX_EXTRA_INFO so our
/// own hook callback can skip self-injected events).
/// Window management: Win32 window enumeration + manipulation APIs.
use std::mem::size_of;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{
    CloseHandle, BOOL, COLORREF, HANDLE, HWND, LPARAM, POINT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::Security::{
    GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_INFORMATION_CLASS, TOKEN_QUERY,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentThreadId, OpenProcess, OpenProcessToken,
    QueryFullProcessImageNameW, TerminateProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetDoubleClickTime, MapVirtualKeyW, SendInput, INPUT, INPUT_0,
    INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC, MOUSEEVENTF_HWHEEL,
    MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEINPUT,
    MOUSE_EVENT_FLAGS, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowW, GetAncestor, GetClassNameW, GetCursorPos, GetForegroundWindow,
    GetSystemMetrics, GetWindowLongW, GetWindowTextLengthW, GetWindowThreadProcessId,
    IsHungAppWindow, IsWindowVisible, SendMessageTimeoutW, SetCursorPos, SetForegroundWindow,
    SetLayeredWindowAttributes, SetWindowLongW, SetWindowPos, ShowWindow, WindowFromPoint, GA_ROOT,
    GWL_EXSTYLE, GWL_STYLE, HWND_BOTTOM, HWND_NOTOPMOST, HWND_TOP, HWND_TOPMOST, LWA_ALPHA,
    SMTO_ABORTIFHUNG, SM_CXDOUBLECLK, SM_CYDOUBLECLK, SM_SWAPBUTTON, SWP_ASYNCWINDOWPOS,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_MINIMIZE, SW_RESTORE,
    WS_EX_LAYERED, WS_EX_TOPMOST,
};

use windows::core::{w, PCWSTR};

use crate::layout::{self, Key};
use crate::vd_api;
use crate::vk::keycode_to_vk;
use capslockx_core::access::Access;
use capslockx_core::hit::Hit;
use capslockx_core::platform::{no_key_gives, Area, ArrangeMode, Front, MouseButton, Scene};
use capslockx_core::{KeyCode, Platform};

// ── Constants ─────────────────────────────────────────────────────────────────

/// Magic tag on SendInput events so our hook callback skips them.
pub const CLX_EXTRA_INFO: usize = 0x434C_5800;

const WS_CAPTION_RAW: u32 = 0x00C0_0000;
const WS_EX_TOOLWINDOW_RAW: u32 = 0x0000_0080;
const WM_CLOSE: u32 = 0x0010;
/// So long a click waits at most for what gives way to the pointer. Browsers take half a second.
const GIVES_WAY: Duration = Duration::from_millis(800);

/// Where the last button went down, and when.
static LAST_PRESS: Mutex<Option<((i32, i32), Instant)>> = Mutex::new(None);

/// Mouse buttons this process holds down, one bit per [`MouseButton`].
static HELD_BUTTONS: AtomicU8 = AtomicU8::new(0);

/// Puts a text on the clipboard, and tells whether it is there. Another program can have the
/// clipboard for a moment.
pub fn copy(text: &str) -> bool {
    (0..5).any(|before| {
        std::thread::sleep(Duration::from_millis(before * 30));
        arboard::Clipboard::new()
            .and_then(|mut clipboard| clipboard.set_text(text))
            .is_ok()
    })
}

/// Let go of every button this process holds. A press outlives its process.
pub fn release_held_buttons() {
    let held = HELD_BUTTONS.swap(0, Ordering::SeqCst);
    for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
        if held & (1 << button as u8) != 0 {
            send(&[mouse_inp(0, 0, 0, button_flag(button, false).0)]);
        }
    }
}

/// Windows takes the buttons of the mouse itself. If the user has exchanged the left and the right
/// one, it does that with those of a program as well.
fn button_flag(button: MouseButton, pressed: bool) -> MOUSE_EVENT_FLAGS {
    let are_exchanged = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    let (down, up) = match (button, are_exchanged) {
        (MouseButton::Left, false) | (MouseButton::Right, true) => {
            (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)
        }
        (MouseButton::Right, false) | (MouseButton::Left, true) => {
            (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP)
        }
        (MouseButton::Middle, _) => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
    };
    if pressed {
        down
    } else {
        up
    }
}

/// What a combo has put down, until it goes up. Nothing overlaps one.
static COMBO: std::sync::Mutex<Vec<Key>> = std::sync::Mutex::new(Vec::new());

/// All of a character at once, or the target sees two broken halves.
fn units(one: &str, up: bool) -> Vec<INPUT> {
    // Browsers ignore a new line that comes as a character.
    if one == "\n" {
        let flags = if up {
            KEYEVENTF_KEYUP
        } else {
            KEYBD_EVENT_FLAGS(0)
        };
        return vec![kbd(keycode_to_vk(KeyCode::Enter), flags)];
    }
    one.encode_utf16()
        .map(|unit| unicode_unit(unit, up))
        .collect()
}

// ── WinPlatform ───────────────────────────────────────────────────────────────

pub struct WinPlatform {
    /// HWND stored during V-hold transparent (0 = none).
    v_hwnd: AtomicUsize,
    /// Monotonic counter for unique prompt-result temp file names.
    prompt_seq: AtomicUsize,
    /// The window `cycle_windows` last aimed at (0 = none). Cycling resumes
    /// from here when the foreground is something we do not track — a Ghost,
    /// an elevated window, a transient dialog. Without it, "foreground not in
    /// list" rewound to the head of the list and cycling could never get past
    /// the offending window.
    last_cycle_target: AtomicUsize,
}

impl WinPlatform {
    pub fn new() -> Self {
        Self {
            last_cycle_target: AtomicUsize::new(0),
            v_hwnd: AtomicUsize::new(0),
            prompt_seq: AtomicUsize::new(0),
        }
    }
}

// ── SendInput helpers ────────────────────────────────────────────────────────

/// Nav-cluster / arrow / right-modifier VKs that require KEYEVENTF_EXTENDEDKEY
/// (they share scancodes with the numpad and need the E0 prefix).
fn is_extended_vk(vk: u16) -> bool {
    matches!(
        vk,
        0x21 | 0x22 | 0x23 | 0x24 | 0x25 | 0x26 | 0x27 | 0x28 // PgUp PgDn End Home ← ↑ → ↓
            | 0x2D | 0x2E                                     // Insert Delete
            | 0x5B | 0x5C                                     // L/R Win
            | 0xA3 | 0xA5 | 0x90 // RCtrl RAlt NumLock
    )
}

/// Build a keyboard INPUT using the SCANCODE (KEYEVENTF_SCANCODE) like AHK's
/// SendEvent — Windows treats scancode injection more like a real hardware key,
/// which (unlike bare virtual-key injection) lets a physically-held Shift modify
/// our injected arrow without the OS "isolating" (lifting) the Shift.
fn kbd(vk: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
    key_event(Key { vk, scan }, flags)
}

fn key_event(Key { vk, scan }: Key, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    let mut f = flags | KEYEVENTF_SCANCODE;
    if is_extended_vk(vk) {
        f |= KEYEVENTF_EXTENDEDKEY;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: f,
                time: 0,
                dwExtraInfo: CLX_EXTRA_INFO,
            },
        },
    }
}

/// One UTF-16 code unit, injected as a character rather than as a key.
///
/// `KEYEVENTF_UNICODE` hands the character straight to the focused window,
/// bypassing the keyboard layout entirely. Nothing about which physical key
/// would produce it, and therefore nothing about Caps Lock, Shift or whether
/// the user is on AZERTY, enters into it.
fn unicode_unit(unit: u16, up: bool) -> INPUT {
    let mut flags = KEYEVENTF_UNICODE;
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: unit,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: CLX_EXTRA_INFO,
            },
        },
    }
}

/// A batch on its way to the injector thread.
///
/// `INPUT` is plain data — integers and a union of them, no pointers — but the
/// `windows` crate does not mark it `Send`, so say so here rather than at every
/// call site.
struct Batch(Vec<INPUT>);
unsafe impl Send for Batch {}

/// The one thread that calls `SendInput`.
///
/// **Nothing may inject input from the keyboard hook callback.** `SendInput` is
/// serviced by the raw input thread, and while our hook callback is running that
/// thread is waiting for the callback to return — so injecting from inside it
/// asks the input system to accept new input while it is blocked on us. It
/// usually works, and then one day it does not: clx froze exactly there after
/// nineteen hours, on `E` (CLX-mode left click) in CLX lock mode. The hook
/// callback entered, called `SendInput` for the mouse-down, and never returned;
/// Windows dropped the hook for exceeding `LowLevelHooksTimeout` and clx went
/// deaf while still looking alive.
///
/// So the hook now only ever decides and returns, and this thread does the
/// injecting. A single consumer over a FIFO channel keeps ordering exactly as it
/// was — batches are delivered in the order they were queued — and a `SendInput`
/// that blocks now costs us later injection instead of the keyboard.
///
/// Callers do not wait for delivery. The one place that needs the effect to have
/// landed, the Ctrl+C round-trip in `brainstorm`, already polls
/// `clipboard_sequence()` for the observable change rather than trusting a
/// synchronous return.
static INJECT_TX: std::sync::OnceLock<std::sync::mpsc::Sender<Batch>> = std::sync::OnceLock::new();

/// Start the injector thread. Call once from `main`, **before the hook exists**.
///
/// Eager on purpose. The first version created the thread lazily on the first
/// `send`, and the first send is the synthetic Space that a Space *tap* emits —
/// which happens inside the hook callback. Spawning a thread there takes the
/// loader lock from inside a low-level keyboard hook, and clx wedged on the first
/// Space press every time, which is a far worse bug than the one being fixed.
///
/// Nothing on the hook path may create a thread, allocate a channel, or load a
/// library. Doing that work at startup is the whole point.
/// Opt-in, because enabling it by default cost a working space bar twice.
///
/// Set `CLX_INJECT_THREAD=1` to route injection through the dedicated thread.
/// Unset, `send` injects inline, which is the long-standing behaviour. The queue
/// path stays off until it is understood rather than assumed.
fn injector_wanted() -> bool {
    matches!(
        std::env::var("CLX_INJECT_THREAD").ok().as_deref(),
        Some("1") | Some("true") | Some("on")
    )
}

pub fn start_injector() {
    if !injector_wanted() || INJECT_TX.get().is_some() {
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel::<Batch>();
    let spawned = std::thread::Builder::new()
        .name("clx-inject".into())
        .spawn(move || {
            crate::hook::debug_log("[inject] thread up");
            loop {
                let Batch(batch) = match rx.recv() {
                    Ok(b) => b,
                    // Only reachable if every sender is dropped, which cannot
                    // happen while INJECT_TX holds one — so if this ever fires it
                    // is the answer to why injection stopped.
                    Err(e) => {
                        crate::hook::crash_log_sync(&format!(
                            "[inject] channel closed ({e}) — injection has stopped"
                        ));
                        return;
                    }
                };
                let want = batch.len();
                let sent = unsafe { SendInput(&batch, size_of::<INPUT>() as i32) };
                if sent as usize != want {
                    // SendInput reports how many events it inserted; anything
                    // short means the input queue rejected the rest, and
                    // GetLastError says why. Silence here is what made the
                    // first attempt undebuggable.
                    let err = unsafe { windows::Win32::Foundation::GetLastError() };
                    crate::hook::crash_log_sync(&format!(
                        "[inject] SendInput inserted {sent}/{want} (last error {:?})",
                        err
                    ));
                } else {
                    crate::hook::debug_log(&format!("[inject] sent {sent} event(s)"));
                }
            }
        })
        .is_ok();
    if spawned {
        let _ = INJECT_TX.set(tx);
        crate::hook::debug_log("[inject] routing injection through the dedicated thread");
    }
}

/// Describe a batch for the diagnostic below: `k:0x20` for a key, `m:flags` for
/// the mouse. Enough to tell *what* is being injected without dumping structs.
fn describe_batch(inputs: &[INPUT]) -> String {
    inputs
        .iter()
        .map(|i| unsafe {
            if i.r#type == INPUT_KEYBOARD {
                format!("k:0x{:02X}", i.Anonymous.ki.wVk.0)
            } else {
                // `mouseData` matters as much as dx/dy: a wheel event carries its
                // delta there and leaves dx/dy at zero, so printing only dx/dy
                // makes scroll traffic look like a storm of zero-delta *moves*.
                // That is not hypothetical — it sent an investigation chasing a
                // phantom "idle mouse jitter" bug that was really R/F scrolling.
                let mi = i.Anonymous.mi;
                format!(
                    "m:0x{:X}({},{},d={})",
                    mi.dwFlags.0, mi.dx, mi.dy, mi.mouseData as i32
                )
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// `CLX_LOG_INJECT=1` logs every injected batch and what was in it.
///
/// Separate from `CLX_DEBUG` because it is noisy and from `CLX_INJECT_THREAD`
/// because the question it answers — *what* is clx injecting — applies to the
/// inline path too. It exists because clx turned out to be injecting ~57 mouse
/// events per second while completely idle, and nothing in the logs said what
/// they were.
fn log_injections() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        matches!(
            std::env::var("CLX_LOG_INJECT").ok().as_deref(),
            Some("1") | Some("true") | Some("on")
        )
    })
}

fn send(inputs: &[INPUT]) {
    if log_injections() {
        crate::hook::debug_log(&format!("[inject] {}", describe_batch(inputs)));
    }
    match INJECT_TX.get() {
        Some(tx) => {
            let n = inputs.len();
            if let Err(e) = tx.send(Batch(inputs.to_vec())) {
                // The receiver is gone, so this event is lost. Say so loudly and
                // fall back, rather than dropping input in silence: a silently
                // dropped injection is a keyboard that stops typing spaces and
                // gives no clue why.
                crate::hook::crash_log_sync(&format!(
                    "[inject] queue send failed ({e}) — injecting inline instead"
                ));
                unsafe {
                    SendInput(inputs, size_of::<INPUT>() as i32);
                }
            } else {
                crate::hook::debug_log(&format!("[inject] queued {n} event(s)"));
            }
        }
        // Injector unavailable (not wanted, or the spawn failed). Inject inline:
        // this is the old behaviour, hazard included, and it is better than a
        // dead keyboard.
        None => unsafe {
            SendInput(inputs, size_of::<INPUT>() as i32);
        },
    }
}

/// Tap a raw virtual-key as an EXTENDED scancode event (down+up), tagged as
/// self-injected so our own hook skips it.
///
/// Used by the Alt+Tab enhancement (`alt_tab.rs`) to emit arrow keys,
/// media/volume keys, and Delete while the Windows task-switcher is focused.
/// Scancode injection (like AHK's `SendEvent`) lets the physically-held Alt
/// modify the injected key — exactly what the switcher's arrow-navigation
/// needs — and multimedia VKs only inject reliably as extended scancodes.
pub fn tap_vk_extended(vk: u16) {
    send(&[
        kbd(vk, KEYEVENTF_EXTENDEDKEY),
        kbd(vk, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP),
    ]);
}

/// True if `key` is currently physically down. Checks the distinguished VK
/// (e.g. VK_LSHIFT 0xA0) and falls back to the combined VK (VK_SHIFT 0x10 /
/// VK_CONTROL 0x11 / VK_MENU 0x12) — the distinguished left/right modifier VKs
/// can read as up via GetAsyncKeyState even while physically held.
fn modifier_held(key: KeyCode) -> bool {
    let vk = keycode_to_vk(key) as i32;
    if unsafe { GetAsyncKeyState(vk) < 0 } {
        return true;
    }
    let combined = match key {
        KeyCode::LShift | KeyCode::RShift => Some(0x10),
        KeyCode::LCtrl | KeyCode::RCtrl => Some(0x11),
        KeyCode::LAlt | KeyCode::RAlt => Some(0x12),
        _ => None,
    };
    combined
        .map(|c| unsafe { GetAsyncKeyState(c) < 0 })
        .unwrap_or(false)
}

/// With only those modifiers that nobody holds: the others are not ours to let go.
fn without_held((key, mods): (Key, Vec<KeyCode>)) -> (Key, Vec<Key>) {
    let ours = mods.into_iter().filter(|m| !modifier_held(*m));
    (key, ours.map(Key::by_place).collect())
}

fn mouse_inp(dx: i32, dy: i32, data: i32, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data as u32,
                dwFlags: MOUSE_EVENT_FLAGS(flags),
                time: 0,
                dwExtraInfo: CLX_EXTRA_INFO,
            },
        },
    }
}

// ── Platform impl ─────────────────────────────────────────────────────────────

impl Platform for WinPlatform {
    fn arrange_preference_changed(&self) {
        // Never do disk I/O on WH_KEYBOARD_LL. Serialize workers and read the
        // latest engine value after acquiring the lock so rapid toggles save
        // the final preference even when worker threads start out of order.
        static SAVE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        std::thread::spawn(|| {
            let _guard = SAVE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let mut cfg = crate::config_store::load();
            cfg.window_arrange_side_by_side = crate::hook::engine()
                .get_config()
                .window_arrange_side_by_side;
            // It says itself what went wrong.
            let _ = crate::config_store::save(&cfg);
        });
    }

    fn open_preferences(&self) {
        // Space+, toggles: pressing it again closes the window instead of
        // stacking another one. The tray menu still uses `open`.
        crate::PREFS.toggle();
    }

    // ── Brainstorm (CLX+B) support ──────────────────────────────────────────

    fn get_clipboard_text(&self) -> String {
        arboard::Clipboard::new()
            .and_then(|mut c| c.get_text())
            .unwrap_or_default()
    }

    fn set_clipboard_text(&self, text: &str) {
        copy(text);
    }

    /// Doesn't open the clipboard, so it can't collide with the app that's
    /// servicing our synthetic Ctrl+C the way a `get_clipboard_text` poll would.
    fn clipboard_sequence(&self) -> Option<u64> {
        use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
        Some(u64::from(unsafe { GetClipboardSequenceNumber() }))
    }

    fn show_brainstorm_overlay(&self, text: &str) {
        crate::overlay::show(text);
    }

    fn hide_brainstorm_overlay(&self) {
        crate::overlay::hide();
    }

    /// Launch the local-AI setup wizard: the prefs window opened in setup mode.
    fn open_brainstorm_setup(&self) {
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe)
                .arg("prefs-window")
                .arg("--setup=brainstorm")
                .spawn();
        }
    }

    /// Show the brainstorm prompt as a SEPARATE process.
    ///
    /// Same rationale as the prefs window: a WebView2 window in the hook process
    /// kills WH_KEYBOARD_LL while focused. `clx prompt-window` shows the native
    /// Slint dialog (~150ms to first paint) and falls back to the Tauri/WebView2
    /// one (~1s until Chromium has rendered) when that cannot start. Both take the
    /// same `<title> <message> <prefill> <out_path>` argv and write the user's input
    /// to that temp file (NOT stdout — WebView2 spawns Chromium helper processes
    /// that may inherit a stdout pipe and hang `.output()`); we wait via
    /// `.status()` then read the file. Absent/empty file = cancelled.
    fn show_prompt_input(&self, title: &str, message: &str, prefill: &str) -> Option<String> {
        let n = self.prompt_seq.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("clx-prompt-{}-{}.txt", std::process::id(), n));
        // Stale-safe: ensure no leftover file from a crashed prior run.
        let _ = std::fs::remove_file(&path);

        // Re-execute ourselves rather than looking for a sidecar. The dialog
        // still runs out-of-process — a UI toolkit in the hook process kills
        // the keyboard hook — but it is the same executable, so the portable
        // build stays a single file.
        let exe = std::env::current_exe().ok()?;
        let mut cmd = std::process::Command::new(exe);
        cmd.arg("prompt-window");
        let status = cmd
            .arg(title)
            .arg(message)
            .arg(prefill)
            .arg(&path)
            // Lets the dialog self-terminate if clx restarts while it's open.
            .env("CLX_PARENT_PID", std::process::id().to_string())
            .status()
            .ok()?;
        let _ = status; // exit code is advisory; the file is the channel.

        let result = std::fs::read_to_string(&path).ok();
        let _ = std::fs::remove_file(&path);
        match result {
            Some(s) if !s.is_empty() => Some(s),
            _ => None,
        }
    }
    fn key_down(&self, key: KeyCode) {
        send(&[kbd(keycode_to_vk(key), KEYBD_EVENT_FLAGS(0))]);
    }
    fn key_up(&self, key: KeyCode) {
        send(&[kbd(keycode_to_vk(key), KEYEVENTF_KEYUP)]);
    }
    fn key_tap(&self, key: KeyCode) {
        let vk = keycode_to_vk(key);
        send(&[kbd(vk, KEYBD_EVENT_FLAGS(0)), kbd(vk, KEYEVENTF_KEYUP)]);
    }
    fn key_tap_extended(&self, key: KeyCode) {
        let vk = keycode_to_vk(key);
        send(&[
            kbd(vk, KEYEVENTF_EXTENDEDKEY),
            kbd(vk, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP),
        ]);
    }

    fn key_tap_n_with_mod(&self, mod_key: KeyCode, key: KeyCode, n: i32) {
        let mod_vk = keycode_to_vk(mod_key);
        let vk = keycode_to_vk(key);
        let n = n.clamp(0, 128) as usize;
        let mod_already_down = unsafe { GetAsyncKeyState(mod_vk as i32) < 0 };
        if mod_already_down {
            let mut inputs = Vec::with_capacity(n * 2);
            for _ in 0..n {
                inputs.push(kbd(vk, KEYBD_EVENT_FLAGS(0)));
                inputs.push(kbd(vk, KEYEVENTF_KEYUP));
            }
            send(&inputs);
        } else {
            let mut inputs = Vec::with_capacity(2 + n * 2);
            inputs.push(kbd(mod_vk, KEYBD_EVENT_FLAGS(0)));
            for _ in 0..n {
                inputs.push(kbd(vk, KEYBD_EVENT_FLAGS(0)));
                inputs.push(kbd(vk, KEYEVENTF_KEYUP));
            }
            inputs.push(kbd(mod_vk, KEYEVENTF_KEYUP));
            send(&inputs);
        }
    }

    fn key_tap_with_mods(&self, key: KeyCode, mods: &[KeyCode], n: i32) {
        let Some((key, ours)) = layout::find(key, mods).map(without_held) else {
            return;
        };
        let n = n.clamp(0, 128) as usize;
        let mut inputs = Vec::with_capacity(ours.len() * 2 + n * 2);
        inputs.extend(ours.iter().map(|m| key_event(*m, KEYBD_EVENT_FLAGS(0))));
        for _ in 0..n {
            inputs.push(key_event(key, KEYBD_EVENT_FLAGS(0)));
            inputs.push(key_event(key, KEYEVENTF_KEYUP));
        }
        inputs.extend(ours.iter().rev().map(|m| key_event(*m, KEYEVENTF_KEYUP)));
        send(&inputs);
    }

    fn can_tap(&self, key: KeyCode, mods: &[KeyCode]) -> Result<(), String> {
        let missing = key.character();
        let missing = missing.filter(|_| layout::find(key, mods).is_none());
        let why = missing.map(|c| no_key_gives(c, !mods.is_empty(), true));
        why.map_or(Ok(()), Err)
    }

    fn key_tap_cmd_or_ctrl(&self, key: KeyCode) {
        self.key_tap_with_mods(key, &[KeyCode::LCtrl], 1);
    }

    /// Reads the hardware state, so it stays correct even when our own hook
    /// has stopped being serviced — the case the Space auto-repeat loop in
    /// `engine.rs` has to survive.
    fn is_key_physically_down(&self, key: KeyCode) -> bool {
        modifier_held(key)
    }

    /// Type text as characters, not as keystrokes.
    ///
    /// The trait's default walks the string pressing virtual keys with Shift
    /// where it thinks Shift is needed, which is wrong here three ways: Caps
    /// Lock inverts the result, there is no virtual key for CJK so Chinese
    /// cannot be typed at all, and the mapping assumes a US layout. All three
    /// matter now that plugins and speech transcripts flow through this
    /// function — a case-inverted `dONE. nOTHING HERE` was how it surfaced.
    ///
    /// `KEYEVENTF_UNICODE` sidesteps the layout completely. Characters outside
    /// the BMP arrive as a surrogate pair, which must travel in the same
    /// `SendInput` batch or the target sees two broken halves.
    fn type_text(&self, text: &str) {
        if text.is_empty() {
            return;
        }
        let mut batch: Vec<INPUT> = Vec::with_capacity(4);
        let mut buf = [0u16; 2];
        for ch in text.chars() {
            if ch == '\n' {
                batch.extend(units("\n", false));
                batch.extend(units("\n", true));
                send(&batch);
                batch.clear();
                continue;
            }
            for unit in ch.encode_utf16(&mut buf) {
                batch.push(unicode_unit(*unit, false));
                batch.push(unicode_unit(*unit, true));
            }
            // One SendInput per character keeps a surrogate pair together
            // while staying well clear of any queue limit on long text.
            send(&batch);
            batch.clear();
        }
    }

    fn can_type(&self, _text: &str) -> Result<(), String> {
        Ok(())
    }

    fn text_down(&self, one: &str) {
        // Of several code points only the last one stays down.
        let last = one.char_indices().last().map_or(0, |(at, _)| at);
        self.type_text(&one[..last]);
        send(&units(&one[last..], false));
    }

    fn text_up(&self, one: &str) {
        let last = one.char_indices().last().map_or(0, |(at, _)| at);
        send(&units(&one[last..], true));
    }

    fn combo_down(&self, key: KeyCode, mods: &[KeyCode]) {
        let Some((key, mut all)) = layout::find(key, mods).map(without_held) else {
            return;
        };
        all.push(key);
        let down = all.iter().map(|key| key_event(*key, KEYBD_EVENT_FLAGS(0)));
        let inputs: Vec<INPUT> = down.collect();
        *COMBO.lock().unwrap_or_else(|e| e.into_inner()) = all;
        send(&inputs);
    }

    fn combo_up(&self, _: KeyCode, _: &[KeyCode]) {
        // What went down, also if a window with another layout is in front now.
        let all = std::mem::take(&mut *COMBO.lock().unwrap_or_else(|e| e.into_inner()));
        let up = all.iter().rev().map(|key| key_event(*key, KEYEVENTF_KEYUP));
        send(&up.collect::<Vec<INPUT>>());
    }

    fn front(&self) -> Result<Front, String> {
        crate::screen_read::front()
    }

    fn screen(&self) -> Result<Area, String> {
        crate::screen_read::screen()
    }

    fn read_ocr(&self, of: Scene, area: Area) -> Result<serde_json::Value, String> {
        let window = number_of(of);
        in_time(move || crate::screen_read::texts(&crate::picture::take(window, area)?, area))
    }

    fn picture(&self, of: Scene, area: Area) -> Result<String, String> {
        let window = number_of(of);
        in_time(move || {
            let png = crate::picture::take(window, area)?.png();
            let png = png.map_err(|e| format!("cannot write the picture: {e}"))?;
            Ok(clx_ipc::base64::encode(&png))
        })
    }

    fn show_taken(&self, area: Area) {
        crate::sign::frame(area);
    }

    fn show_note(&self, text: &str, time: Duration) -> Result<(), String> {
        crate::sign::note(text, time);
        Ok(())
    }

    fn introduce_agents(&self, may_close: bool) {
        match may_close {
            true => crate::AGENTS.show_or_close(),
            false => crate::AGENTS.open(),
        }
    }

    fn read_tree(&self, beyond: bool) -> Result<String, String> {
        in_time(move || crate::screen_read::tree(beyond))
    }

    fn hit(&self, id: &str, x: i32, y: i32) -> Result<Hit, String> {
        let id = id.to_owned();
        in_time(move || crate::screen_read::hit(&id, POINT { x, y }))
    }

    fn reveal(&self, id: &str) -> Result<(), String> {
        let id = id.to_owned();
        in_time(move || crate::screen_read::reveal(&id))
    }

    fn pick(&self, id: &str) -> Result<(), String> {
        let id = id.to_owned();
        in_time(move || crate::screen_read::pick(&id))
    }

    fn windows(&self) -> Result<Vec<Front>, String> {
        in_time(crate::programs::windows)
    }

    fn bring_to_front(&self, window: &Front) -> Result<(), String> {
        let id = window.id;
        in_time(move || crate::programs::bring_to_front(id))
    }

    fn is_in_front(&self, window: &Front) -> bool {
        unsafe { GetForegroundWindow() }.0 as u64 == window.id
    }

    fn open_app(&self, name: &str) -> Result<Box<dyn Fn() -> bool>, String> {
        let name = name.to_owned();
        match in_time(move || crate::programs::open(&name)) {
            Ok(is_there) => Ok(is_there),
            // It can wait there because Windows asks for administrator rights.
            Err(why) => Err(able(Access::Read).err().unwrap_or(why)),
        }
    }

    fn allows(&self, what: Access) -> Result<(), String> {
        // So that `serve_for_a_while` needs no change to the settings of the user.
        if cfg!(test) && std::env::var_os("CLX_DO_READ_IN_TEST").is_some() {
            return Ok(());
        }
        let allowed = crate::config_store::clx_do();
        crate::show_clx_do(allowed);
        allowed.check(what, None)
    }

    fn able(&self, what: Access) -> Result<(), String> {
        able(what)
    }

    fn mouse_move(&self, dx: i32, dy: i32) {
        send(&[mouse_inp(dx, dy, 0, MOUSEEVENTF_MOVE.0)]);
    }
    fn mouse_move_to(&self, x: i32, y: i32) -> bool {
        // Synchronous, exact, and clamped to the desktop by the OS. SendInput's
        // absolute mode would round through a 0..65535 grid.
        unsafe { SetCursorPos(x, y) }.is_ok()
    }
    fn clamp_to_screens(&self, x: i32, y: i32) -> (i32, i32) {
        // As `SetCursorPos` does it: the nearest point of the nearest monitor.
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let monitor = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) };
        if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
            return (x, y);
        }
        let r = info.rcMonitor;
        (
            x.clamp(r.left, (r.right - 1).max(r.left)),
            y.clamp(r.top, (r.bottom - 1).max(r.top)),
        )
    }
    fn cursor_pos(&self) -> Option<(i32, i32)> {
        let mut at = POINT::default();
        unsafe { GetCursorPos(&mut at) }.ok()?;
        Some((at.x, at.y))
    }
    fn scroll_v(&self, delta: i32) {
        // Core sends delta in pixels. Windows MOUSEEVENTF_WHEEL uses
        // WHEEL_DELTA (120) units where 120 = one notch ≈ 3 lines ≈ ~48px.
        // Scale: 1px → 120/48 = 2.5 wheel units.
        let wheel = (delta as f64 * 2.5) as i32;
        send(&[mouse_inp(
            0,
            0,
            wheel.clamp(-16384, 16384),
            MOUSEEVENTF_WHEEL.0,
        )]);
    }
    fn scroll_h(&self, delta: i32) {
        let wheel = (delta as f64 * 2.5) as i32;
        send(&[mouse_inp(
            0,
            0,
            wheel.clamp(-16384, 16384),
            MOUSEEVENTF_HWHEEL.0,
        )]);
    }
    fn ready_to_press(&self) {
        let start = Instant::now();
        while start.elapsed() < GIVES_WAY && crate::screen_read::is_giving_way() {
            std::thread::sleep(Duration::from_millis(10));
        }
        let last = *LAST_PRESS.lock().unwrap_or_else(|e| e.into_inner());
        let Some((((x, y), when), here)) = last.zip(self.cursor_pos()) else {
            return;
        };
        let (wide, high, time) = unsafe {
            (
                GetSystemMetrics(SM_CXDOUBLECLK),
                GetSystemMetrics(SM_CYDOUBLECLK),
                GetDoubleClickTime(),
            )
        };
        if (x - here.0).abs() <= wide && (y - here.1).abs() <= high {
            // Programs compare the times of the messages, which are less exact.
            let time = Duration::from_millis(u64::from(time) + 20);
            std::thread::sleep(time.saturating_sub(when.elapsed()));
        }
    }
    fn can_point_here(&self) -> Result<(), String> {
        let Some((x, y)) = self.cursor_pos() else {
            return Ok(());
        };
        let top = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
        if !top.is_invalid() && is_out_of_reach(crate::programs::pid_of(top)) {
            return Err(crate::screen_read::PROTECTED.into());
        }
        Ok(())
    }
    fn mouse_button(&self, button: MouseButton, pressed: bool) {
        let flag = button_flag(button, pressed).0;
        let bit = 1 << button as u8;
        if pressed {
            HELD_BUTTONS.fetch_or(bit, Ordering::SeqCst);
        }
        send(&[mouse_inp(0, 0, 0, flag)]);
        if pressed {
            let at = self.cursor_pos().unwrap_or_default();
            *LAST_PRESS.lock().unwrap_or_else(|e| e.into_inner()) = Some((at, Instant::now()));
        } else {
            HELD_BUTTONS.fetch_and(!bit, Ordering::SeqCst);
        }
    }

    // ── Window management ─────────────────────────────────────────────────────

    /// Cycle windows in order:
    ///   1. Windows on the current monitor (first → last)
    ///   2. Next monitor's windows on the same virtual desktop
    ///   3. Next virtual desktop's first monitor's first window
    fn cycle_windows(&self, dir: i32) {
        let windows = get_app_windows();
        if windows.is_empty() {
            // Empty desktop: nothing to cycle, so Z / Shift+Z step to the
            // next / previous virtual desktop (and land on its first / last
            // window) instead of doing nothing.
            vd_api::step_desktop_and_focus(dir);
            return;
        }
        let fg = unsafe { GetForegroundWindow() };

        // Where to resume from. The foreground is usually one of ours; when it
        // is not — a Ghost window, an elevated app, a transient dialog we
        // filter out — carry on from the window we last aimed at instead of
        // rewinding to the head of the list. The rewind was what let cycling
        // orbit the same few windows and never get past the offending one.
        let pos = windows.iter().position(|&h| h == fg).or_else(|| {
            let last = self.last_cycle_target.load(Ordering::Relaxed);
            if last == 0 {
                None
            } else {
                windows.iter().position(|&h| h.0 as usize == last)
            }
        });

        let next = match pos {
            Some(i) => i as i32 + dir,
            None => {
                // No idea where we are: enter from the end we are travelling
                // away from, so this step lands on the first / last window.
                if dir > 0 {
                    0
                } else {
                    windows.len() as i32 - 1
                }
            }
        };

        if next < 0 || next as usize >= windows.len() {
            // Ran off the end: continue into the next / previous desktop and
            // land on its first / last window. The wrap is deliberate — one
            // closed loop across every desktop.
            vd_api::step_desktop_and_focus(dir);
            return;
        }

        let target = windows[next as usize];
        // Nobody asks whether it came. `SetForegroundWindow` returns FALSE in
        // plenty of cases where it did the right thing. Treating that as
        // "refused, try the next one" made a single Z skip the whole list.
        give_front(target);
        // Remember it either way: the next press resumes from here even if the
        // foreground ended up somewhere we do not recognise.
        self.last_cycle_target
            .store(target.0 as usize, Ordering::Relaxed);
    }

    fn foreground_captures_input(&self) -> bool {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.0.is_null() {
                return false;
            }
            let mut cls = [0u16; 48];
            let n = GetClassNameW(hwnd, &mut cls).max(0) as usize;
            let class = String::from_utf16_lossy(&cls[..n.min(cls.len())]);
            if CAPTURING_CLASSES.iter().any(|c| *c == class) {
                return true;
            }
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            process_captures_input(pid)
        }
    }

    /// A latched key's key-up never arrived. Record why.
    ///
    /// The usual cause is UIPI: a non-elevated `WH_KEYBOARD_LL` hook receives
    /// nothing at all while the foreground window belongs to a
    /// higher-integrity process — Task Manager, or the DWM-owned `Ghost`
    /// window raised in front of an unresponsive app.
    ///
    /// This writes to the log and nothing else. It deliberately does **not**
    /// pop anything up: the user is mid-keystroke in another window, and
    /// stealing focus to explain that we lost focus is worse than the problem.
    fn on_input_lost(&self) {
        // Rate-limit: one line per 30 s, however many models trip at once.
        use std::sync::atomic::AtomicU64;
        static LAST_REPORT: AtomicU64 = AtomicU64::new(0);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let last = LAST_REPORT.load(Ordering::Relaxed);
        if now.saturating_sub(last) < 30 {
            return;
        }
        LAST_REPORT.store(now, Ordering::Relaxed);

        let (desc, blocked) = describe_foreground_block();
        crate::hook::crash_log_sync(&format!(
            "[on_input_lost] key-up never arrived; foreground={} blocked={}              (clx elevated: {})",
            desc,
            blocked,
            crate::is_elevated()
        ));
    }

    /// Escape hatch from a full-screen RDP / VM window (double-tap
    /// LCtrl+LAlt+LShift — see `capslockx_core::modules::rdp_escape`).
    ///
    /// Sends the focused window to the bottom of the Z-order *without*
    /// minimizing it — the remote session keeps running underneath — then
    /// activates the taskbar, which is what actually breaks `mstsc`'s
    /// keyboard grab. AHK did the same via `WinSet Bottom` +
    /// `WinActivate ahk_class Shell_TrayWnd`.
    fn send_active_window_to_back(&self) {
        // Off the hook thread. This attaches input queues and steals the
        // foreground, both of which are input-synchronous operations that must
        // never run inside the `WH_KEYBOARD_LL` callback — the same hazard that
        // forced virtual-desktop COM onto its own worker.
        std::thread::spawn(|| {
            let r = std::panic::catch_unwind(escape_foreground_window);
            if r.is_err() {
                crate::hook::crash_log_sync("[PANIC] recovered in escape_foreground_window");
            }
        });
    }

    fn arrange_windows(&self, mode: ArrangeMode) {
        match mode {
            ArrangeMode::SideBySide => arrange_side_by_side(),
            ArrangeMode::Stacked => arrange_stacked(),
        }
    }

    fn close_tab(&self) {
        self.key_tap_cmd_or_ctrl(KeyCode::W);
    }

    fn close_window(&self) {
        let hwnd = unsafe { GetForegroundWindow() };
        self.cycle_windows(1);
        unsafe {
            // SendMessageW is synchronous: against a window whose thread has
            // stopped pumping (TeraCopy mid-copy, anything showing a Ghost) it
            // never returns, and since this runs on a thread spawned per press
            // every Shift+X would strand one forever. SMTO_ABORTIFHUNG gives
            // up instead.
            let _ = SendMessageTimeoutW(
                hwnd,
                WM_CLOSE,
                WPARAM(0),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                2000,
                None,
            );
        }
    }

    fn kill_window(&self) {
        let hwnd = unsafe { GetForegroundWindow() };
        self.cycle_windows(1);
        unsafe {
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid != 0 {
                if let Ok(h) = OpenProcess(PROCESS_TERMINATE, BOOL(0), pid) {
                    let _ = TerminateProcess(h, 1);
                    let _ = CloseHandle(h);
                }
            }
        }
    }

    fn set_window_transparent(&self, alpha: u8) {
        let hwnd = unsafe { GetForegroundWindow() };
        self.v_hwnd.store(hwnd.0 as usize, Ordering::Relaxed);
        set_layered_alpha(hwnd, alpha);
        unsafe {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    fn restore_window(&self) {
        let raw = self.v_hwnd.swap(0, Ordering::Relaxed);
        if raw != 0 {
            let hwnd = HWND(raw as *mut _);
            set_layered_alpha(hwnd, 255);
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    HWND_NOTOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }

    fn toggle_window_topmost(&self) {
        let hwnd = unsafe { GetForegroundWindow() };
        let exstyle = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 };
        unsafe {
            if exstyle & WS_EX_TOPMOST.0 != 0 {
                set_layered_alpha(hwnd, 255);
                let _ = SetWindowPos(
                    hwnd,
                    HWND_NOTOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            } else {
                set_layered_alpha(hwnd, 200);
                let _ = SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }

    // ── Virtual desktop ────────────────────────────────────────────────────────

    // Both desktop methods run inside the WH_KEYBOARD_LL callback, where COM
    // calls are refused (see vd_api module docs). They only post to the
    // clx-vd-worker thread, which does COM-first / hotkey-fallback itself.

    fn switch_to_desktop(&self, idx: u32) {
        vd_api::switch_desktop(idx.clamp(1, 10) as usize);
    }

    fn restart(&self) {
        // Spawn a new instance of ourselves, then exit.
        if let Ok(exe) = std::env::current_exe() {
            let wd =
                std::env::current_dir().unwrap_or_else(|_| exe.parent().unwrap().to_path_buf());
            let _ = std::process::Command::new(&exe).current_dir(wd).spawn();
        }
        // Not `process::exit` — that is the ExitProcess path that leaves an
        // unkillable zombie still holding the keyboard hook, which would then
        // starve the instance we just spawned. See `main::hard_exit`.
        crate::hard_exit(0);
    }

    fn move_window_to_desktop(&self, idx: u32) {
        // Capture the foreground window *now*, on the hook thread, so the
        // worker moves the window the user was actually looking at.
        let hwnd = unsafe { GetForegroundWindow() };
        vd_api::move_window_to_desktop(hwnd.0 as isize, idx.clamp(1, 10) as usize);
    }
}

// ── Window enumeration ────────────────────────────────────────────────────────

extern "system" fn enum_callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // `extern "system"` callback invoked by EnumWindows: a panic unwinding out of
    // here would abort the process. Catch it and stop enumeration (BOOL(0)) with a
    // partial list rather than crashing.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        enum_callback_inner(hwnd, lparam)
    }))
    .unwrap_or(BOOL(0))
}

fn enum_callback_inner(hwnd: HWND, lparam: LPARAM) -> BOOL {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let exstyle = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if style & WS_CAPTION_RAW == 0 {
            return BOOL(1);
        }
        if exstyle & WS_EX_TOOLWINDOW_RAW != 0 {
            return BOOL(1);
        }
        if GetWindowTextLengthW(hwnd) == 0 {
            return BOOL(1);
        }
        // Windows CLX cannot drive are dropped here rather than skipped by each
        // caller, so cycling, tiling and cross-desktop focus all agree that they
        // simply are not there.
        if window_is_unreachable(hwnd) {
            return BOOL(1);
        }

        // Skip cloaked windows (e.g. UWP apps on other virtual desktops).
        let mut cloaked: u32 = 0;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut _,
            std::mem::size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return BOOL(1);
        }
        (&mut *(lparam.0 as *mut Vec<HWND>)).push(hwnd);
        BOOL(1)
    }
}

/// Get out of a session that has swallowed the keyboard, and hand the host
/// machine back to the user.
///
/// Sending the window to the bottom is not enough on its own: a full-screen
/// RDP keeps the foreground, so every keystroke still travels to the guest and
/// the user is no better off. The gesture has to actually move focus somewhere
/// they can work.
///
/// Three steps, each verified rather than assumed:
///
/// 1. Drop the offender to the bottom of the Z-order, without activating
///    anything (that is the part that already behaved correctly).
/// 2. Give the foreground to the best remaining window — the topmost one from
///    `get_app_windows()`, which already excludes windows CLX cannot drive, so
///    this lands the user on something usable rather than on the taskbar.
///    `SetForegroundWindow` is refused unless the caller owns the foreground or
///    handled the last input, and CLX's hook *swallowed* the keystroke that got
///    us here, so it qualifies for neither: the input queues are briefly
///    attached to borrow that right, the way every focus-stealing tool has to.
/// 3. **Check whether it worked**, and if the offender still holds the
///    foreground, minimize it. Minimizing needs no activation rights at all, so
///    it always succeeds — the window vanishes rather than merely sinking, which
///    is a worse outcome than step 2 but strictly better than being stuck.
fn escape_foreground_window() {
    unsafe {
        let stuck = GetForegroundWindow();
        if stuck.0.is_null() {
            return;
        }

        let _ = SetWindowPos(
            stuck,
            HWND_BOTTOM,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );

        // Prefer a real window to return to; fall back to the shell.
        let target = get_app_windows()
            .into_iter()
            .find(|&h| h != stuck)
            .or_else(|| match FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) {
                Ok(tray) if !tray.0.is_null() => Some(tray),
                _ => None,
            });

        if let Some(target) = target {
            give_front(target);
        }

        // Verify. The foreground change is synchronous once granted, but a
        // short settle avoids reading the state mid-switch.
        std::thread::sleep(std::time::Duration::from_millis(120));
        if GetForegroundWindow() == stuck {
            crate::hook::crash_log_sync(
                "[escape] foreground refused to move — minimizing the window instead",
            );
            let _ = ShowWindow(stuck, SW_MINIMIZE);
        }
    }
}

/// Window classes belonging to sessions that forward the whole keyboard to a
/// guest. `TscShellContainerClass` is mstsc — the reported case, and the one a
/// cross-desktop step lands on when a full-screen RDP owns that desktop.
const CAPTURING_CLASSES: &[&str] = &[
    "TscShellContainerClass", // mstsc — Remote Desktop Connection (verified)
    "RAIL_WINDOW",            // RemoteApp
    "VMPlayerFrame",          // VMware Player
    "VMUIFrame",              // VMware Workstation
    "VMConnectMainWindow",    // Hyper-V virtual machine connection
    "VBoxSDL",                // VirtualBox, SDL front end
];

/// VirtualBox is the awkward one: its main window is a Qt widget whose class is
/// a generic `Qt<version>QWindowIcon`-style name that changes between builds and
/// is shared with every other Qt application on the machine, so matching on it
/// would be both fragile and far too broad. It is caught by executable name in
/// `CAPTURING_EXES` instead. Hyper-V's `vmconnect` is really an RDP client under
/// the skin and is expected to behave exactly like mstsc — both are listed, and
/// both still want a live check.

/// Executables whose windows capture the keyboard but whose class names are too
/// generic to match on (Qt and Electron shells, mostly). Cached per PID like
/// the elevation check — this is consulted once per physics tick.
fn process_captures_input(pid: u32) -> bool {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static CACHE: std::sync::OnceLock<Mutex<HashMap<u32, bool>>> = std::sync::OnceLock::new();
    const CAPTURING_EXES: &[&str] = &[
        "mstsc.exe",      // Remote Desktop Connection
        "msrdc.exe",      // Windows App / Remote Desktop client
        "vmconnect.exe",  // Hyper-V VM connection
        "vmware-vmx.exe", // VMware
        "vmware.exe",
        "vmplayer.exe",
        "virtualbox.exe",   // VirtualBox manager, when a VM is embedded
        "virtualboxvm.exe", // VirtualBox VM window — the usual one
        "vboxsdl.exe",
        "vmconnect.exe",
    ];
    if pid == 0 {
        return false;
    }
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(&known) = cache.lock().unwrap().get(&pid) {
        return known;
    }
    let captures = unsafe {
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, BOOL(0), pid)
            .map(|process| {
                let mut buf = [0u16; 260];
                let mut len = buf.len() as u32;
                let ok = QueryFullProcessImageNameW(
                    process,
                    PROCESS_NAME_WIN32,
                    windows::core::PWSTR(buf.as_mut_ptr()),
                    &mut len,
                )
                .is_ok();
                let _ = CloseHandle(process);
                if !ok {
                    return false;
                }
                let path = String::from_utf16_lossy(&buf[..len as usize]).to_ascii_lowercase();
                let exe = path.rsplit('\\').next().unwrap_or("").to_string();
                CAPTURING_EXES.iter().any(|e| *e == exe)
            })
            .unwrap_or(false)
    };
    let mut map = cache.lock().unwrap();
    if map.len() > 512 {
        map.clear();
    }
    map.insert(pid, captures);
    captures
}

/// `TokenUIAccess` — is this process flagged as assistive technology?
///
/// Not in the `windows` crate's constant set at the version we build against, so
/// it is spelled out here. Value 26 from `TOKEN_INFORMATION_CLASS`.
const TOKEN_UI_ACCESS: TOKEN_INFORMATION_CLASS = TOKEN_INFORMATION_CLASS(26);

/// `pid`'s executable file name, without its directory. `None` when the process
/// cannot be opened, which for our purposes reads as "something we cannot see
/// into" rather than as an error.
fn process_image_name(pid: u32) -> Option<String> {
    let full = process_image_path(pid)?;
    Some(full.rsplit(['\\', '/']).next().unwrap_or(&full).to_string())
}

pub(crate) fn process_image_path(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, BOOL(0), pid).ok()?;
        let mut buf = [0u16; 260];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(process);
        if !ok {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// What a process's token says about our ability to deal with its windows.
#[derive(Clone, Copy, Default)]
struct ProcessReach {
    /// Higher integrity than us — we cannot drive it, and focusing it costs us
    /// the keyboard hook.
    elevated: bool,
    /// `TokenUIAccess`: assistive technology. Skipped whatever our own
    /// elevation, because the reason is different — see `window_is_unreachable`.
    assistive: bool,
}

/// `ask_reach`, once.
///
/// Cached per PID: neither answer changes during a process's lifetime, and this
/// is consulted for every window on every cycle tick — up to a few hundred times
/// a second — so the token query must happen once, not per call.
fn process_reach(pid: u32) -> ProcessReach {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static CACHE: std::sync::OnceLock<Mutex<HashMap<u32, ProcessReach>>> =
        std::sync::OnceLock::new();

    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(&known) = cache.lock().unwrap().get(&pid) {
        return known;
    }
    let reach = ask_reach(pid);
    let mut map = cache.lock().unwrap();
    // PIDs churn; keep the table from growing without bound over a long session.
    if map.len() > 512 {
        map.clear();
    }
    map.insert(pid, reach);
    reach
}

/// Ask `pid`'s token both questions.
///
/// A process we cannot even open a token on (dwm, anything protected) counts as
/// elevated, which is the right answer for the case that matters: the DWM
/// `Ghost` window's owner.
fn ask_reach(pid: u32) -> ProcessReach {
    if pid == 0 {
        return ProcessReach {
            elevated: true,
            assistive: false,
        };
    }
    unsafe {
        match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, BOOL(0), pid) {
            // Cannot even ask — protected or higher integrity.
            Err(_) => ProcessReach {
                elevated: true,
                assistive: false,
            },
            Ok(process) => {
                let mut token = HANDLE::default();
                let verdict = if OpenProcessToken(process, TOKEN_QUERY, &mut token).is_ok() {
                    let mut elevation = TOKEN_ELEVATION::default();
                    let mut len = 0u32;
                    let ok = GetTokenInformation(
                        token,
                        TokenElevation,
                        Some(&mut elevation as *mut _ as *mut _),
                        std::mem::size_of::<TOKEN_ELEVATION>() as u32,
                        &mut len,
                    )
                    .is_ok();
                    // `PROCESS_QUERY_LIMITED_INFORMATION` is deliberately
                    // permissive and succeeds against ordinary elevated apps, so
                    // the open alone proves nothing — the token is the answer.
                    let elevated = ok && elevation.TokenIsElevated != 0;

                    // UIAccess marks assistive technology: Magnifier, Narrator,
                    // the on-screen keyboard. Two independent reasons to treat
                    // those as absent. They are not documents to cycle between —
                    // nobody Alt-Tabs *to* the magnifier — and empirically
                    // landing on one is where CLX+Z stopped hearing the keyboard,
                    // Magnifier being the report that prompted this. The flag is
                    // the general form of what was previously a list of
                    // executables that never stopped growing.
                    let mut ui_access = 0u32;
                    let mut ui_len = 0u32;
                    let assistive = GetTokenInformation(
                        token,
                        TOKEN_UI_ACCESS,
                        Some(&mut ui_access as *mut _ as *mut _),
                        std::mem::size_of::<u32>() as u32,
                        &mut ui_len,
                    )
                    .is_ok()
                        && ui_access != 0;

                    let _ = CloseHandle(token);
                    ProcessReach {
                        elevated,
                        assistive,
                    }
                } else {
                    ProcessReach {
                        elevated: true,
                        assistive: false,
                    }
                };
                let _ = CloseHandle(process);
                verdict
            }
        }
    }
}

/// Whether Windows lets clx do `what` now. It would not say so afterwards.
pub(crate) fn able(what: Access) -> Result<(), String> {
    if !crate::raw_input::reaches_the_user() {
        let why = "locked: the screen is locked, or Windows is asking for administrator rights";
        return Err(why.into());
    }
    match what {
        Access::Keys if front_is_out_of_reach() => Err(crate::screen_read::OUT_OF_REACH.into()),
        _ => Ok(()),
    }
}

/// Windows lets only the program in front do that, or the one that got the last input. So for
/// a moment clx shares the input of the one in front.
pub(crate) fn give_front(target: HWND) {
    unsafe {
        let front = GetForegroundWindow();
        let (ours, theirs) = (GetCurrentThreadId(), GetWindowThreadProcessId(front, None));
        let attached = theirs != 0
            && theirs != ours
            && crate::picture::answers(front)
            && AttachThreadInput(ours, theirs, BOOL(1)).as_bool();
        // Windows lets only the one do this that the last input came from. This is one that
        // does nothing.
        send(&[mouse_inp(0, 0, 0, 0)]);
        let _ = SetForegroundWindow(target);
        // To the top, without waiting for its program.
        let how = SWP_NOMOVE | SWP_NOSIZE | SWP_ASYNCWINDOWPOS;
        let _ = SetWindowPos(target, HWND_TOP, 0, 0, 0, 0, how);
        if attached {
            let _ = AttachThreadInput(ours, theirs, BOOL(0));
        }
    }
}

/// `None` for all of the screen.
fn number_of(scene: Scene) -> Option<u64> {
    match scene {
        Scene::Window(front) => Some(front.id),
        Scene::Screen => None,
    }
}

/// For what other programs have a part in. One of them can keep it for ever, in spite of the
/// limits that Windows has for that, and then only the thread is lost.
fn in_time<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let (done, result) = std::sync::mpsc::channel();
    let started = std::thread::Builder::new()
        .name("clx-look".into())
        .spawn(move || done.send(work()));
    started.map_err(|e| format!("cannot start to look: {e}"))?;
    // More than a slow program needs that answers at all.
    match result.recv_timeout(Duration::from_secs(15)) {
        Ok(result) => result,
        Err(RecvTimeoutError::Timeout) => Err(crate::screen_read::BUSY.into()),
        Err(RecvTimeoutError::Disconnected) => Err("clx made a mistake there".into()),
    }
}

fn front_is_out_of_reach() -> bool {
    let mut pid = 0;
    let front = unsafe { GetForegroundWindow() };
    if front.is_invalid() {
        return false;
    }
    unsafe { GetWindowThreadProcessId(front, Some(&mut pid)) };
    is_out_of_reach(pid)
}

/// Whether Windows keeps this clx from reading and driving the windows of `pid`. Asked anew
/// each time: Windows gives the number of a process that ended to another one, and here a
/// wrong answer would refuse what works.
pub(crate) fn is_out_of_reach(pid: u32) -> bool {
    ask_reach(pid).elevated && !process_reach(std::process::id()).elevated
}

/// Should this window be invisible to every window-management feature?
///
/// Four kinds, and the outcome is the same for all of them: they are treated as
/// though they do not exist — not skipped in cycling only, but absent from the
/// single list that cycling, tiling and cross-desktop focus all read.
///
/// 1. the DWM `Ghost` stand-in raised in front of an app that stopped responding
/// 2. the unresponsive app itself — focusing it just summons the ghost
/// 3. assistive technology (Magnifier, Narrator, the on-screen keyboard), which
///    is not a window anyone means to cycle *to*, and which is where CLX+Z was
///    observed to stop hearing the keyboard
/// 4. higher-integrity windows, *when clx is not elevated*. An elevated clx can
///    drive them perfectly well, so it must not hide them from itself.
///
/// Note the asymmetry between 3 and 4: elevation is about what we are *able* to
/// drive, so it depends on our own token, whereas an assistive-technology
/// surface is not a cycling destination no matter who is asking.
unsafe fn window_is_unreachable(hwnd: HWND) -> bool {
    let mut cls = [0u16; 16];
    let n = GetClassNameW(hwnd, &mut cls);
    if n == 5 && String::from_utf16_lossy(&cls[..5]) == "Ghost" {
        return true;
    }
    if IsHungAppWindow(hwnd).as_bool() {
        return true;
    }
    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    let reach = process_reach(pid);
    if reach.assistive {
        return true;
    }
    static SELF_ELEVATED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *SELF_ELEVATED.get_or_init(crate::is_elevated) {
        return false; // we outrank everything an ordinary user can run
    }
    reach.elevated
}

/// Enumerate visible app windows, ordered by monitor index then HWND value.
///
/// Cycling order: current monitor's windows → next monitor → … → desktop switch.
pub(crate) fn get_app_windows() -> Vec<HWND> {
    let mut v: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(
            Some(enum_callback),
            LPARAM(&mut v as *mut Vec<HWND> as isize),
        );
    }
    // Sort by (monitor_index, hwnd) so cycling goes through all windows on one
    // monitor before moving to the next.  Within a monitor, HWND order is stable
    // (doesn't shift on focus change, unlike Z-order from EnumWindows).
    v.sort_by_key(|&h| {
        let mon = unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) };
        (mon.0 as usize, h.0 as usize)
    });
    v
}

/// Print the window list CLX+Z cycles through, and the windows it hides.
///
/// Behind `clx windows`. Every cycling-flood report so far has turned on *which
/// window we landed on*, and answering that from the outside meant guessing.
/// This asks the same predicates the real list does — `window_is_unreachable`
/// and `process_reach` — so the two cannot drift apart.
pub fn dump_window_list() {
    let mut all: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(
            Some(enum_all_captioned),
            LPARAM(&mut all as *mut Vec<HWND> as isize),
        );
    }
    let cycled = get_app_windows();

    println!("CLX+Z cycles through {} window(s):", cycled.len());
    for hwnd in &cycled {
        println!("  {}", unsafe { describe_window(*hwnd) });
    }

    let hidden: Vec<HWND> = all
        .into_iter()
        .filter(|h| !cycled.iter().any(|c| c.0 == h.0))
        .collect();
    println!("\nhidden from every window feature ({}):", hidden.len());
    for hwnd in hidden {
        let reason = unsafe {
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let reach = process_reach(pid);
            let mut cls = [0u16; 16];
            let n = GetClassNameW(hwnd, &mut cls);
            if n == 5 && String::from_utf16_lossy(&cls[..5]) == "Ghost" {
                "DWM ghost of an unresponsive app"
            } else if IsHungAppWindow(hwnd).as_bool() {
                "not responding"
            } else if reach.assistive {
                "assistive technology (TokenUIAccess)"
            } else if reach.elevated {
                "higher integrity than clx"
            } else {
                // Cloaked is the ordinary case: UWP apps on another desktop.
                "cloaked, or on another virtual desktop"
            }
        };
        println!("  {}  — {}", unsafe { describe_window(hwnd) }, reason);
    }
}

/// Everything `enum_callback_inner` would consider, *before* it starts rejecting.
extern "system" fn enum_all_captioned(hwnd: HWND, lparam: LPARAM) -> BOOL {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool()
            || GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CAPTION_RAW == 0
            || GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW_RAW != 0
            || GetWindowTextLengthW(hwnd) == 0
        {
            return BOOL(1);
        }
        (&mut *(lparam.0 as *mut Vec<HWND>)).push(hwnd);
        BOOL(1)
    }
}

/// `hwnd class=… pid=… exe`, for the dump. Deliberately avoids `GetWindowTextW`,
/// which sends `WM_GETTEXT` and would block on exactly the hung windows this is
/// most needed for.
unsafe fn describe_window(hwnd: HWND) -> String {
    let mut cls = [0u16; 64];
    let n = GetClassNameW(hwnd, &mut cls).max(0) as usize;
    let class = String::from_utf16_lossy(&cls[..n.min(cls.len())]);
    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    let exe = process_image_name(pid).unwrap_or_else(|| "?".into());
    format!(
        "hwnd=0x{:X} pid={:<6} {:<28} {}",
        hwnd.0 as usize, pid, class, exe
    )
}

/// Describe the foreground window, and say whether it is one our hook cannot
/// see past.
///
/// "Cannot see past" is `process_is_unreachable`: the process token's
/// `TokenElevation`, plus "we could not open it at all" for protected
/// processes. It is emphatically *not* "OpenProcess failed" —
/// `PROCESS_QUERY_LIMITED_INFORMATION` is deliberately permissive and succeeds
/// against ordinary elevated apps (measured: `fg_query=True fg_elevated=1`),
/// which is why the earlier version of this function reported `blocked=false`
/// for every window that was genuinely blocking us. The DWM `Ghost` window is
/// called out by name because it is the common case and the useful thing to
/// say.
fn describe_foreground_block() -> (String, bool) {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return ("(none)".into(), false);
        }
        let mut cls = [0u16; 64];
        let n = GetClassNameW(hwnd, &mut cls).max(0) as usize;
        let class = String::from_utf16_lossy(&cls[..n.min(cls.len())]);
        let hung = IsHungAppWindow(hwnd).as_bool();

        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        // Was: "OpenProcess failed ⇒ higher integrity". That inference is wrong —
        // PROCESS_QUERY_LIMITED_INFORMATION succeeds against ordinary elevated
        // apps (measured: fg_query=True while fg_elevated=1), so it reported
        // blocked=false for every genuinely blocked window. Ask the token.
        let reach = process_reach(pid);
        let opaque = reach.elevated || reach.assistive;

        let mut label = if class == "Ghost" {
            format!("{} (无响应程序的替身窗口 / DWM ghost)", class)
        } else {
            class
        };
        if hung {
            label.push_str(" [无响应 / not responding]");
        }
        (label, opaque)
    }
}

// ── Virtual desktop hotkey fallback (Win+Ctrl+Arrow) ─────────────────────────
//
// Both helpers are called from the clx-vd-worker thread when the COM API is
// unavailable; the hook itself never sends these.

/// Blind single step in `dir` direction (+1 or -1) via Win+Ctrl+Arrow.
pub(crate) fn navigate_desktops_step(dir: i32) {
    const VK_LWIN: u16 = 0x5B;
    const VK_LCTRL: u16 = 0xA2;
    const VK_LEFT: u16 = 0x25;
    const VK_RIGHT: u16 = 0x27;
    let vk_dir = if dir > 0 { VK_RIGHT } else { VK_LEFT };
    send(&[
        kbd(VK_LWIN, KEYBD_EVENT_FLAGS(0)),
        kbd(VK_LCTRL, KEYBD_EVENT_FLAGS(0)),
        kbd(vk_dir, KEYBD_EVENT_FLAGS(0)),
        kbd(vk_dir, KEYEVENTF_KEYUP),
        kbd(VK_LCTRL, KEYEVENTF_KEYUP),
        kbd(VK_LWIN, KEYEVENTF_KEYUP),
    ]);
}

/// Navigate from desktop `from` to desktop `to` by sending Win+Ctrl+Left/Right.
pub(crate) fn navigate_desktops(from: usize, to: usize) {
    // VK codes
    const VK_LWIN: u16 = 0x5B;
    const VK_LCTRL: u16 = 0xA2;
    const VK_LEFT: u16 = 0x25;
    const VK_RIGHT: u16 = 0x27;

    let (count, vk_dir) = if to > from {
        (to - from, VK_RIGHT)
    } else {
        (from - to, VK_LEFT)
    };

    // Hold Win+Ctrl
    send(&[
        kbd(VK_LWIN, KEYBD_EVENT_FLAGS(0)),
        kbd(VK_LCTRL, KEYBD_EVENT_FLAGS(0)),
    ]);
    // Tap direction key `count` times
    for _ in 0..count {
        send(&[
            kbd(vk_dir, KEYBD_EVENT_FLAGS(0)),
            kbd(vk_dir, KEYEVENTF_KEYUP),
        ]);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    // Release Win+Ctrl
    send(&[
        kbd(VK_LCTRL, KEYEVENTF_KEYUP),
        kbd(VK_LWIN, KEYEVENTF_KEYUP),
    ]);
}

// ── Transparency helpers ──────────────────────────────────────────────────────

fn set_layered_alpha(hwnd: HWND, alpha: u8) {
    unsafe {
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if ex & WS_EX_LAYERED.0 == 0 {
            SetWindowLongW(hwnd, GWL_EXSTYLE, (ex | WS_EX_LAYERED.0) as i32);
        }
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
    }
}

// ── Window arrangement ────────────────────────────────────────────────────────

fn get_work_rect(hwnd: HWND) -> (i32, i32, i32, i32) {
    unsafe {
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            let r = mi.rcWork;
            (r.left, r.top, r.right - r.left, r.bottom - r.top)
        } else {
            (0, 0, 1920, 1080)
        }
    }
}

fn fast_resize(hwnd: HWND, x: i32, y: i32, w: i32, h: i32) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_RESTORE);
        let _ = SetWindowPos(
            hwnd,
            HWND(std::ptr::null_mut()),
            x,
            y,
            w,
            h,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        );
    }
}

fn arrange_side_by_side() {
    let windows = get_app_windows();
    let n = windows.len();
    if n == 0 {
        return;
    }
    let fg = unsafe { GetForegroundWindow() };
    let (ax, ay, aw, ah) = get_work_rect(fg);
    let (rows, cols) = if aw <= ah {
        let c = (n as f64).sqrt() as usize;
        let c = c.max(1);
        (n.div_ceil(c), c)
    } else {
        let r = (n as f64).sqrt() as usize;
        let r = r.max(1);
        (r, n.div_ceil(r))
    };
    for (k, &hwnd) in windows.iter().enumerate() {
        let nx = (k % cols) as i32;
        let ny = (k / cols) as i32;
        let sw = aw / cols as i32;
        let sh = ah / rows as i32;
        let mut x = ax + nx * sw - 8;
        let mut y = ay + ny * sh;
        let mut w = sw + 16;
        let mut h = sh + 8;
        let dx = (ax - x).max(0);
        x += dx;
        w -= dx;
        let dy = (ay - y).max(0);
        y += dy;
        h -= dy;
        w = w.min(ax + aw - x);
        h = h.min(ay + ah - 1 - y);
        fast_resize(hwnd, x, y, w, h);
    }
}

fn arrange_stacked() {
    let windows = get_app_windows();
    let n = windows.len();
    if n == 0 {
        return;
    }
    let fg = unsafe { GetForegroundWindow() };
    let (ax, ay, aw, ah) = get_work_rect(fg);
    let dx = 72_i32.min(aw / n as i32);
    let dy = 32_i32.min(ah / n as i32);
    let w = (aw / 2).max(aw - 2 * dx - (n as i32 - 2) * dx + dx);
    let h = (ah / 2).max(ah - 2 * dy - (n as i32 - 2) * dy + dy);

    // Resize all windows.
    for (k, &hwnd) in windows.iter().enumerate() {
        let x = ax + dx * k as i32;
        let y = ay + dy * (n - k - 1) as i32;
        fast_resize(hwnd, x, y, w, h);
    }

    // Z-order: card deck fan-out from current window.
    // Current = topmost, neighbors next, farthest = bottom.
    // Example: [0,1,2,3,4] current=2 → raise order: 0,4,1,3,2
    let current_idx = windows.iter().position(|&h| h == fg).unwrap_or(0);
    let mut z_order: Vec<usize> = (0..n).collect();
    z_order.sort_by(|&a, &b| {
        let da = (a as isize - current_idx as isize).unsigned_abs();
        let db = (b as isize - current_idx as isize).unsigned_abs();
        db.cmp(&da)
    });
    unsafe {
        for &idx in &z_order {
            let hwnd = windows[idx];
            let _ = SetWindowPos(
                hwnd,
                HWND(std::ptr::null_mut()),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        // Restore focus to the current window.
        let _ = SetForegroundWindow(fg);
    }
}
