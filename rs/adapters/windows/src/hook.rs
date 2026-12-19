use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc;
/// Windows WH_KEYBOARD_LL hook – bridges Win32 key events to ClxEngine.
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetClassNameW, GetForegroundWindow, GetMessageW,
    GetWindowThreadProcessId, KillTimer, SetTimer, SetWindowsHookExW, UnhookWindowsHookEx, HHOOK,
    KBDLLHOOKSTRUCT, MSG, WH_KEYBOARD_LL,
};

use crate::output::{WinPlatform, CLX_EXTRA_INFO};
use crate::shm::SharedState;
use crate::vk::vk_to_keycode;
use capslockx_core::{ClxConfig, ClxEngine, CoreResponse};

// ── Raw HHOOK stored as usize for atomic access ───────────────────────────────

static HOOK_RAW: AtomicUsize = AtomicUsize::new(0);

/// How many times the hook callback has run. Compared against
/// `raw_input::key_event_count()` to request a liveness probe when delivery stalls.
static HOOK_CALLS: AtomicU64 = AtomicU64::new(0);

// ── Engine (initialised once via init_engine before hook installs) ────────────

static ENGINE: OnceLock<Arc<ClxEngine>> = OnceLock::new();

// Serialize recovered releases with hook dispatch, so an old UP cannot reset
// a model between a new DOWN and its activation. The ticker uses try_lock:
// a callback that is itself stuck must not strand the ticker behind it.
static INPUT_STATE: Mutex<crate::release_state::ReleaseState> =
    Mutex::new(crate::release_state::ReleaseState::new());

// ── Shared memory (set from main before hook install) ────────────────────────

static SHM: OnceLock<SharedState> = OnceLock::new();

/// Last tray-active state for edge detection (0 = off, 1 = on, u32::MAX = uninitialised).
static LAST_TRAY_ACTIVE: AtomicU32 = AtomicU32::new(u32::MAX);

/// Channel sender to the tray/cursor worker thread. `None` until `init_tray_worker`
/// is called. The hook callback must NEVER call Tauri or SystemParametersInfoW
/// directly — those can block on GUI locks held by threads waiting on the hook,
/// creating a 3-way deadlock that leaves the process unkillable.
static TRAY_TX: OnceLock<mpsc::Sender<bool>> = OnceLock::new();

/// Spawn the tray/cursor-visibility worker thread. Must be called once before
/// `install_hook()`. The worker coalesces bursts of edge events so a rapid
/// on/off/on flicker only triggers the most recent state.
pub fn init_tray_worker() {
    let (tx, rx) = mpsc::channel::<bool>();
    if TRAY_TX.set(tx).is_err() {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("clx-tray-worker".into())
        .spawn(move || {
            while let Ok(first) = rx.recv() {
                // Coalesce any backlog so we only apply the latest state.
                let mut latest = first;
                while let Ok(next) = rx.try_recv() {
                    latest = next;
                }
                // Firewall each iteration: `update_tray_icon` posts to the UI
                // thread (it must never block on it -- see its doc comment)
                // and `cursor_visibility` calls into Win32. A panic here would
                // otherwise kill this worker for the rest of the session (tray
                // icon + cursor visibility would silently stop tracking mode),
                // or abort the process if it unwound through a framework WndProc.
                let r = std::panic::catch_unwind(|| {
                    crate::update_tray_icon(latest);
                    if latest {
                        crate::cursor_visibility::enable();
                    } else {
                        crate::cursor_visibility::disable();
                    }
                });
                if r.is_err() {
                    crash_log_sync("[PANIC] recovered in clx-tray-worker");
                }
            }
        });
}

/// Store the shared memory handle so the hook callback can publish mode changes.
pub fn init_shared_state(shm: SharedState) {
    let _ = SHM.set(shm);
}

/// Get a reference to the shared memory state (if initialised).
pub fn get_shared_state() -> Option<&'static SharedState> {
    SHM.get()
}

// ── Win32 message constants ───────────────────────────────────────────────────

const WM_KEYDOWN: u32 = 0x0100;
const WM_KEYUP: u32 = 0x0101;
const WM_SYSKEYDOWN: u32 = 0x0104;
const WM_SYSKEYUP: u32 = 0x0105;
const LLKHF_UP: u32 = 0x80;
const LLKHF_INJECTED: u32 = 0x10;
const LLKHF_ALTDOWN: u32 = 0x20;

// ── Public API ────────────────────────────────────────────────────────────────

pub fn init_engine(config: ClxConfig) {
    // Drive AccModel ticks from the main thread (via SetTimer) instead of
    // background threads.  This ensures SendInput runs on the hook thread,
    // avoiding phantom modifier key-up events from cross-thread injection.
    capslockx_core::acc_model::set_external_tick(true);
    let platform = Arc::new(WinPlatform::new());
    ENGINE.set(ClxEngine::with_config(platform, config)).ok();
}

pub fn engine() -> Arc<ClxEngine> {
    ENGINE
        .get()
        .expect("init_engine must be called before engine()")
        .clone()
}

/// Which hook thread currently owns the registration.
///
/// A thread whose generation no longer matches has been superseded and retires
/// itself. This is how a wedged hook thread is replaced rather than repaired: the
/// blocked one cannot be rescued, so a fresh one takes over and the old one
/// leaves when (if) it ever comes back.
static HOOK_GENERATION: AtomicU64 = AtomicU64::new(0);

/// Install the WH_KEYBOARD_LL hook on a **dedicated thread** and spawn the
/// AccModel ticker.
///
/// The hook used to live on the Tauri/UI thread, because a low-level hook
/// installed elsewhere would not fire while one of clx's *own* windows had focus
/// — cross-thread hook delivery cannot get through the process's serialized input
/// queue. That reason is gone: prefs, the prompt and the overlay are all separate
/// processes now (`clx prefs-window` and friends), so this process owns no
/// focusable window for the hook to be blind to.
///
/// What the old arrangement cost, on the other hand, was measured: when a hook
/// callback blocked, it took the UI thread with it, and with the UI thread went
/// the message pump, the tray menu, and the `SetTimer` that the hook watchdog
/// was running on — so the one mechanism meant to notice a dead hook died
/// alongside it. A thread whose only job is to own the hook and pump its
/// messages can be abandoned and replaced; the UI thread cannot.
pub fn install_hook() {
    HOOK_GENERATION.store(1, Ordering::SeqCst);
    spawn_hook_thread(1);
    spawn_hook_supervisor();

    // Test affordance: drop our own hook after N ms, exactly as Windows does
    // when a callback overruns `LowLevelHooksTimeout`. The watchdog should then
    // notice and start a replacement.
    //
    // This exists because the watchdog's recovery path had already failed once in
    // the field without anyone noticing — it was sitting on the thread that dies.
    // A recovery mechanism nobody has ever seen recover is a guess, and there is
    // no other way to provoke this from outside the process.
    if let Ok(ms) = std::env::var("CLX_TEST_DROP_HOOK_MS") {
        if let Ok(ms) = ms.parse::<u64>() {
            std::thread::Builder::new()
                .name("clx-test-drop-hook".into())
                .spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(ms));
                    crash_log_sync("[hook] TEST: dropping the hook on purpose");
                    uninstall_hook();
                    TEST_PROBE_REQUESTED.store(true, Ordering::Release);
                })
                .ok();
        }
    }

    // Cursor-visibility nudge timer stays on the UI thread: it calls
    // SystemParametersInfoW, which has no business anywhere near the hook.
    unsafe {
        SetTimer(None, 0, 250, Some(nudge_timer_proc));
    }

    // High-frequency ticker thread for AccModel physics (~166 FPS).
    // Uses timeBeginPeriod(1) for 1ms Sleep resolution, then sleeps ~6ms
    // per tick. SendInput for mouse movement works fine cross-thread.
    // A low-frequency SetTimer (250ms) handles cursor-visibility nudges
    // that don't need high frequency.
    std::thread::Builder::new()
        .name("clx-ticker".into())
        .spawn(|| {
            use std::sync::atomic::AtomicU64;
            static TICK_COUNT: AtomicU64 = AtomicU64::new(0);
            static LAST_LOG: AtomicU64 = AtomicU64::new(0);

            // Request 1ms timer resolution from Windows.
            unsafe {
                windows::Win32::Media::timeBeginPeriod(1);
            }

            loop {
                std::thread::sleep(std::time::Duration::from_millis(6)); // ~166 FPS

                if let Some(engine) = ENGINE.get() {
                    // Raw release reconciliation. See `RECONCILE_RELEASES`
                    // for why it was briefly switched off and why that was a
                    // false alarm; it runs here, on the ticker, never on the
                    // hook thread.
                    if RECONCILE_RELEASES {
                        reconcile_releases(engine);
                    }
                    engine.tick();
                }

                // FPS logging — every 2 seconds.
                let count = TICK_COUNT.fetch_add(1, Ordering::Relaxed) + 1;
                let now_ms = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64;
                let last = LAST_LOG.load(Ordering::Relaxed);
                if last == 0 {
                    LAST_LOG.store(now_ms, Ordering::Relaxed);
                    TICK_COUNT.store(0, Ordering::Relaxed);
                } else if now_ms - last >= 2000 {
                    let elapsed_s = (now_ms - last) as f64 / 1000.0;
                    let fps = count as f64 / elapsed_s;
                    debug_log(&format!(
                        "[CLX] tick: {:.1} FPS ({} ticks in {:.1}s)",
                        fps, count, elapsed_s
                    ));
                    LAST_LOG.store(now_ms, Ordering::Relaxed);
                    TICK_COUNT.store(0, Ordering::Relaxed);
                }
            }
        })
        .expect("failed to spawn ticker thread");
}

unsafe extern "system" fn nudge_timer_proc(_hwnd: HWND, _msg: u32, _id: usize, _time: u32) {
    // Also an `extern "system"` callback — same panic firewall rationale as
    // `keyboard_proc`. Swallow on panic (the nudge is best-effort cosmetics).
    let _ = std::panic::catch_unwind(|| {
        let active = LAST_TRAY_ACTIVE.load(Ordering::Relaxed);
        if active != 0 && active != u32::MAX {
            crate::cursor_visibility::nudge();
        }
    });
}

/// Replace the hook after Windows has removed it, or after its thread wedged.
///
/// Deliberately *not* an in-place reinstall on the calling thread. A low-level
/// hook must be owned by a thread that pumps messages, and the caller here is the
/// supervisor, which does not. More importantly, the failure this recovers from
/// includes "the hook thread is blocked inside a callback and will never return",
/// which no amount of work on that thread can fix. So a new generation takes
/// over; the old thread retires if it is merely idle, and is abandoned if it is
/// stuck.
fn replace_hook_thread() {
    // Drop the stale registration so an abandoned thread's hook stops being
    // consulted. Unhooking one Windows already removed simply fails, which is
    // why the result is ignored.
    let old = HOOK_RAW.swap(0, Ordering::SeqCst) as *mut _;
    if !std::ptr::eq(old, std::ptr::null()) {
        unsafe {
            let _ = UnhookWindowsHookEx(HHOOK(old));
        }
    }
    let next = HOOK_GENERATION.load(Ordering::SeqCst) + 1;
    // Bumped before the new thread starts so a live old thread notices it has
    // been superseded even if the new one is slow to install.
    HOOK_GENERATION.store(next, Ordering::SeqCst);
    spawn_hook_thread(next);
}

// A non-character key-up carries no typed text and cannot leave a key held.
// Live hooks consume it before engine dispatch or calling the next hook.
const PROBE_TAG: usize = 0x434C5850;
static PROBE_ACKS: AtomicU64 = AtomicU64::new(0);
static TEST_PROBE_REQUESTED: AtomicBool = AtomicBool::new(false);
thread_local! {
    static THREAD_GENERATION: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Some(true): delivered and acknowledged; Some(false): delivered but unanswered.
/// None: no trustworthy evidence (UIPI, locked desktop, shutdown).
fn probe_hook() -> Option<bool> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VK_NONAME,
    };
    if crate::SHUTDOWN.load(Ordering::Relaxed)
        || !crate::raw_input::on_input_desktop()
        || foreground_outranks_us()
    {
        return None;
    }
    let before = PROBE_ACKS.load(Ordering::Acquire);
    let event = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VK_NONAME,
                dwFlags: KEYEVENTF_KEYUP,
                dwExtraInfo: PROBE_TAG,
                ..Default::default()
            },
        },
    };
    // Never run SendInput on the hook, UI, ticker, or normal output worker.
    // A slow foreign hook must not strand those threads behind our diagnostic.
    if unsafe { SendInput(&[event], std::mem::size_of::<INPUT>() as i32) } != 1 {
        return None;
    }
    std::thread::sleep(std::time::Duration::from_millis(250));
    if !crate::raw_input::on_input_desktop() || foreground_outranks_us() {
        return None;
    }
    Some(PROBE_ACKS.load(Ordering::Acquire) != before)
}

/// True when the foreground window belongs to a process we may not reach:
/// elevated while we are not. UIPI then hides that window's keystrokes from our
/// LL hook (raw input still counts them) and silently drops our SendInput probe
/// while SendInput still reports success. Both look exactly like a dead hook,
/// which made the supervisor replace a healthy hook every 10 s for as long as,
/// say, an admin terminal had focus. Unknown (cannot open the process) counts
/// as outranking: the probe is then inconclusive, never a replacement.
fn foreground_outranks_us() -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    static SELF_ELEVATED: OnceLock<bool> = OnceLock::new();
    if *SELF_ELEVATED.get_or_init(crate::is_elevated) {
        return false;
    }
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 {
            return false;
        }
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return true;
        };
        let mut token = HANDLE::default();
        let opened = OpenProcessToken(process, TOKEN_QUERY, &mut token).is_ok();
        let _ = CloseHandle(process);
        if !opened {
            return true;
        }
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
        let _ = CloseHandle(token);
        !ok || elevation.TokenIsElevated != 0
    }
}

/// Raw/hook counter divergence used to replace healthy hooks and leak threads.
/// Confirm with two positive injection attempts instead, and rate-limit attempts.
/// This worker is independent of engine locks, the ticker, and the UI pump.
fn spawn_hook_supervisor() {
    std::thread::Builder::new()
        .name("clx-hook-supervisor".into())
        .spawn(|| {
            use std::time::{Duration, Instant};
            let mut health = crate::hook_health::HookHealth::default();
            let mut next_probe = Instant::now();
            // Consecutive replacements whose successor also went silent. A hook
            // that keeps "dying" right after a verified install is not dead: some
            // condition we cannot see is hiding it. Back off rather than churn
            // (each swap drops keys mid-press), up to 10 minutes between tries.
            let mut churn: u32 = 0;
            loop {
                std::thread::sleep(Duration::from_millis(250));
                if crate::SHUTDOWN.load(Ordering::Relaxed) {
                    break;
                }
                if HOOK_GENERATION.load(Ordering::SeqCst) == 0 {
                    continue;
                }
                let raw = crate::raw_input::key_event_count();
                let calls = HOOK_CALLS.load(Ordering::Relaxed);
                if foreground_outranks_us() {
                    // Keys typed into an elevated window never reach our hook;
                    // absorb them so they don't read as a stall afterwards.
                    health.needs_probe(raw, calls.wrapping_add(1));
                    health.needs_probe(raw, calls);
                    continue;
                }
                let suspicious = health.needs_probe(raw, calls);
                let test_requested = TEST_PROBE_REQUESTED.swap(false, Ordering::AcqRel);
                if (!suspicious && !test_requested) || Instant::now() < next_probe {
                    continue;
                }
                next_probe = Instant::now() + Duration::from_secs(10);
                let first = probe_hook();
                let second = if first == Some(false) {
                    probe_hook()
                } else {
                    None
                };
                if crate::SHUTDOWN.load(Ordering::Relaxed) {
                    break;
                }
                if crate::hook_health::confirmed_missing([first, second]) {
                    crash_log_sync(&format!(
                        "[hook] gen {}: two delivered probes unanswered; replacing",
                        HOOK_GENERATION.load(Ordering::SeqCst)
                    ));
                    replace_hook_thread();
                    // Verify the replacement, so a successful install isn't mistaken
                    // for restored callback delivery. Do not spawn endlessly on failure.
                    std::thread::sleep(Duration::from_millis(250));
                    crash_log_sync(&format!("[hook] replacement probe: {:?}", probe_hook()));
                    churn = churn.saturating_add(1);
                    let wait = Duration::from_secs((10u64 << churn.min(6)).min(600));
                    next_probe = Instant::now() + wait;
                    if churn > 1 {
                        crash_log_sync(&format!(
                            "[hook] {churn} replacements in a row; next check in {}s",
                            wait.as_secs()
                        ));
                    }
                } else {
                    if first == Some(true) {
                        churn = 0;
                    }
                    crash_log_sync(&format!(
                        "[hook] raw-input suspicion not confirmed: {:?}, {:?}; keeping hook",
                        first, second
                    ));
                }
            }
        })
        .expect("failed to spawn hook supervisor");
}

/// Own the hook on a thread of its own, and pump the messages that keep it
/// serviced.
///
/// A low-level hook is delivered to the installing thread's message queue, so a
/// hook thread without a `GetMessage` loop receives nothing. The loop also gives
/// us the retirement check: a superseded generation exits and unhooks, which is
/// what makes replacing a wedged hook safe rather than merely hopeful.
fn spawn_hook_thread(generation: u64) {
    let spawned = std::thread::Builder::new()
        .name(format!("clx-hook-{generation}"))
        .spawn(move || unsafe {
            THREAD_GENERATION.set(generation);
            let hmod = GetModuleHandleW(None).unwrap_or_default();
            let hhook = match SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), hmod, 0) {
                Ok(hhook) => hhook,
                Err(error) => {
                    crash_log_sync(&format!("[hook] gen {generation}: install failed: {error}"));
                    return;
                }
            };
            // Never write HOOK_GENERATION here: the supervisor owns it. A slow
            // install that finished after a newer generation was ordered would
            // otherwise roll it back and strand the newer hook's handle.
            if HOOK_GENERATION.load(Ordering::SeqCst) != generation {
                let _ = UnhookWindowsHookEx(hhook);
                return;
            }
            HOOK_RAW.store(hhook.0 as usize, Ordering::SeqCst);
            if HOOK_GENERATION.load(Ordering::SeqCst) != generation {
                let _ = HOOK_RAW.compare_exchange(
                    hhook.0 as usize,
                    0,
                    Ordering::SeqCst,
                    Ordering::SeqCst,
                );
                let _ = UnhookWindowsHookEx(hhook);
                return;
            }
            crash_log_sync(&format!("[hook] gen {generation} installed and pumping"));
            // GetMessage must wake even without keyboard input, otherwise old
            // generations stay parked forever after being unhooked.
            let retire_timer = SetTimer(None, 0, 250, None);

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                if crate::SHUTDOWN.load(Ordering::Relaxed) {
                    break;
                }
                if HOOK_GENERATION.load(Ordering::SeqCst) != generation {
                    crash_log_sync(&format!("[hook] gen {generation} superseded — retiring"));
                    break;
                }
                DispatchMessageW(&msg);
            }
            if retire_timer != 0 {
                let _ = KillTimer(None, retire_timer);
            }
            // The supervisor may already have unhooked this handle and stored a
            // newer one; only unhook what is still ours.
            if HOOK_RAW
                .compare_exchange(hhook.0 as usize, 0, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                let _ = UnhookWindowsHookEx(hhook);
            }
        })
        .is_ok();
    if !spawned {
        crash_log_sync("[hook] could not spawn the hook thread — clx has no keyboard");
    }
}

pub fn uninstall_hook() {
    let raw = HOOK_RAW.swap(0, Ordering::SeqCst) as *mut _;
    if !std::ptr::eq(raw, std::ptr::null()) {
        unsafe {
            let _ = UnhookWindowsHookEx(HHOOK(raw));
        }
    }
}

// ── Hook callback ─────────────────────────────────────────────────────────────

unsafe extern "system" fn keyboard_proc(n_code: i32, w_param: WPARAM, l_param: LPARAM) -> LRESULT {
    // Panic firewall. This is an `extern "system"` boundary: if a panic unwound
    // out of here (engine dispatch, a module, a COM call), Rust would abort the
    // whole process (STATUS_STACK_BUFFER_OVERRUN / 0xC0000409). Catch it, log it,
    // and pass the key through so a transient bug degrades to one dropped hotkey
    // instead of taking clx down.
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
        keyboard_proc_inner(n_code, w_param, l_param)
    })) {
        Ok(r) => r,
        Err(_) => {
            crash_log_sync("[PANIC] recovered in keyboard_proc — passing key through");
            call_next(n_code, w_param, l_param)
        }
    }
}

unsafe fn keyboard_proc_inner(n_code: i32, w_param: WPARAM, l_param: LPARAM) -> LRESULT {
    if n_code < 0 {
        return call_next(n_code, w_param, l_param);
    }

    if THREAD_GENERATION.get() != HOOK_GENERATION.load(Ordering::SeqCst) {
        return call_next(n_code, w_param, l_param);
    }
    // Superseded callbacks must not mask failure of the active generation.
    HOOK_CALLS.fetch_add(1, Ordering::Relaxed);
    let kb = &*(l_param.0 as *const KBDLLHOOKSTRUCT);
    if kb.flags.0 & LLKHF_INJECTED != 0 && kb.dwExtraInfo == PROBE_TAG {
        PROBE_ACKS.fetch_add(1, Ordering::Release);
        return LRESULT(1);
    }

    let flags = kb.flags.0;

    let msg = w_param.0 as u32;
    let is_up = (flags & LLKHF_UP) != 0;
    let pressed = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN) && !is_up;
    let released = matches!(msg, WM_KEYUP | WM_SYSKEYUP) && is_up;

    let code = vk_to_keycode(kb.vkCode);
    let injected = (flags & LLKHF_INJECTED) != 0;
    let is_ours = injected && kb.dwExtraInfo == CLX_EXTRA_INFO;

    // Debug: log ALL key events with the currently focused window so we can tell
    // whether the hook fires while a given window (e.g. the prefs WebView2) has
    // focus. Gated by debug_enabled() so the GetForegroundWindow/class lookup
    // never runs on the hot path in production.
    if debug_enabled() && (pressed || released) {
        debug_log(&format!(
            "[hook] vk=0x{:02X} {:?} {} inj={} ours={} fg=[{}]",
            kb.vkCode,
            code,
            if pressed { "DN" } else { "UP" },
            injected,
            is_ours,
            fg_window_desc()
        ));
    }

    // Skip events injected by us
    if is_ours {
        return call_next(n_code, w_param, l_param);
    }

    if !pressed && !released {
        return call_next(n_code, w_param, l_param);
    }

    // AHK-parity Alt+Tab / Win+Tab switcher enhancement. While a task-switcher
    // window is focused and Alt is held, remap WASD→arrows, the media/volume
    // pad (Q E R F T G H J K L M), and X/C→close. Runs before engine dispatch
    // and only on non-injected Alt+<key> key-downs, so ordinary typing and CLX
    // mode are untouched. LLKHF_ALTDOWN gates the class lookup off the hot path.
    if pressed && (flags & LLKHF_ALTDOWN) != 0 && crate::alt_tab::try_handle(kb.vkCode) {
        return LRESULT(1);
    }

    let engine = ENGINE.get().expect("init_engine not called");
    // Bookkeeping only under INPUT_STATE, never the engine call: a callback
    // stuck inside the engine while holding it would wedge every replacement
    // hook generation too. And never wait long for it — the ticker only holds it
    // for plain bookkeeping, so a short bounded spin is enough; past that, skip
    // the bookkeeping (reconcile then simply can't recover this key) rather than
    // stall all system keyboard input.
    if let Some(slot) = crate::release_state::key_slot(kb.scanCode, flags & 0x01 != 0, kb.vkCode) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(5);
        loop {
            match INPUT_STATE.try_lock() {
                Ok(mut input) => {
                    input.hook_event(slot, kb.vkCode, pressed, kb.time);
                    break;
                }
                Err(std::sync::TryLockError::Poisoned(e)) => {
                    e.into_inner().hook_event(slot, kb.vkCode, pressed, kb.time);
                    break;
                }
                Err(std::sync::TryLockError::WouldBlock) => {
                    if std::time::Instant::now() >= deadline {
                        break;
                    }
                    std::hint::spin_loop();
                }
            }
        }
    }
    let resp = engine.on_key_event(code, pressed);
    if debug_enabled() {
        debug_log(&format!(
            "[hook] -> {:?} mode={}",
            resp,
            engine.state().mode()
        ));
    }

    publish_mode(engine);

    match resp {
        CoreResponse::Suppress => LRESULT(1),
        CoreResponse::PassThrough => {
            // Hotstrings watch what the user actually types, so only keys that
            // reach the app count — a suppressed CLX gesture never appears in the
            // document and must not appear in the buffer either.
            //
            // This is a channel push and nothing else. The layout lookup, the
            // matching and the backspaces all happen on the watcher's own thread,
            // because a hook callback is the one place none of that belongs.
            if pressed {
                crate::typed_text::observe(kb.vkCode as u16, kb.scanCode);
            }
            call_next(n_code, w_param, l_param)
        }
    }
}

/// Master switch for raw release reconciliation.
///
/// Briefly set to `false` on 2026-09-23 while chasing a hook death that looked
/// correlated with it. It was not: with reconciliation off, the hook still died
/// after the first Space. That whole session ran with five unkillable zombie
/// clx processes each holding a `WH_KEYBOARD_LL` registration, so every result
/// from it — including that one — is untrustworthy. Re-enabled to be retested
/// on a clean machine.
const RECONCILE_RELEASES: bool = true;

fn reconcile_releases(engine: &ClxEngine) {
    let mut input = match INPUT_STATE.try_lock() {
        Ok(input) => input,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return,
    };
    // Decide under the lock, act after dropping it: emergency_stop and
    // release_missed_key inject input and may log, and the hook must never wait
    // behind that.
    let cancelled = crate::raw_input::take_cancel();
    if cancelled {
        input.clear();
    }
    let mut missed = Vec::new();
    crate::raw_input::drain_releases(|slot, time| {
        if let Some(vk) = input.take_release(slot, time) {
            missed.push(vk);
        }
    });
    let seq = input.seq();
    drop(input);
    if cancelled {
        engine.emergency_stop();
    }
    let mut recovered = Vec::new();
    if !missed.is_empty() {
        // A key event since the decision may be a fresh press of the same key;
        // releasing it now would cancel a hold the user just started.
        let unchanged = match INPUT_STATE.try_lock() {
            Ok(i) => i.seq() == seq,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner().seq() == seq,
            Err(std::sync::TryLockError::WouldBlock) => false,
        };
        if unchanged {
            for vk in missed {
                if engine.release_missed_key(vk_to_keycode(vk)) {
                    recovered.push(vk);
                }
            }
        }
    }
    if cancelled || !recovered.is_empty() {
        publish_mode(engine);
    }
    if cancelled {
        crash_log_sync("[input-reconcile] input desktop lost or observer resumed; cancelled input");
    }
    for vk in recovered {
        crash_log_sync(&format!(
            "[input-reconcile] recovered missed UP vk=0x{vk:02X}"
        ));
    }
}

fn publish_mode(engine: &ClxEngine) {
    // Publish current mode to shared memory so AHK extensions can read it.
    let mode = engine.state().mode();
    if let Some(shm) = SHM.get() {
        shm.write_mode(mode);
    }

    // Dispatch mode-edge transitions to the tray worker. The hook callback
    // must never call Tauri or SystemParametersInfoW directly — sending on an
    // mpsc channel is wait-free (one atomic CAS + a malloc) and safe here.
    // Cursor-visibility nudges are handled by the SetTimer tick instead.
    let active = u32::from(mode != 0);
    let prev = LAST_TRAY_ACTIVE.swap(active, Ordering::Relaxed);
    if prev != active {
        if let Some(tx) = TRAY_TX.get() {
            let _ = tx.send(active != 0);
        }
    }
}

/// Channel to the background log writer. `Some(_)` only when CLX_DEBUG is set.
/// `None` → logging disabled → `debug_log` is a no-op (no disk I/O, no alloc).
static DEBUG_TX: OnceLock<Option<mpsc::Sender<String>>> = OnceLock::new();

fn log_path() -> Option<std::path::PathBuf> {
    std::env::var("TEMP")
        .ok()
        .map(|tmp| std::path::PathBuf::from(format!(r"{}\capslockx_hook.log", tmp)))
}

/// Initialise debug logging. Call once early in `main`.
///
/// Logging is **off by default** and only enabled when `CLX_DEBUG` is set (and
/// not empty/"0"). This matters because `debug_log` is called several times per
/// keystroke from inside the WH_KEYBOARD_LL callback — the old version did a
/// synchronous file open+append+write there, stalling the system input path and
/// bloating a multi-MB log. When enabled, writes are handed to a background
/// thread so the hook callback never touches the disk.
pub fn init_debug_log() {
    let enabled = std::env::var("CLX_DEBUG")
        .map(|v| !v.is_empty() && v != "0")
        .unwrap_or(false);
    if !enabled {
        let _ = DEBUG_TX.set(None);
        return;
    }
    let (tx, rx) = mpsc::channel::<String>();
    let _ = std::thread::Builder::new()
        .name("clx-debug-log".into())
        .spawn(move || {
            use std::io::Write as _;
            let Some(path) = log_path() else { return };
            let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
            else {
                return;
            };
            while let Ok(line) = rx.recv() {
                let _ = writeln!(file, "{} {}", now_ms(), line);
                // Drain any backlog before flushing so bursts batch into one flush.
                while let Ok(next) = rx.try_recv() {
                    let _ = writeln!(file, "{} {}", now_ms(), next);
                }
                let _ = file.flush();
            }
        });
    let _ = DEBUG_TX.set(Some(tx));
}

/// Milliseconds since the Unix epoch — used to timestamp log lines so a
/// separate focus poller can be time-correlated with hook activity.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// Cheap check used to gate expensive per-key logging (string formatting +
/// GetForegroundWindow) so it only runs when CLX_DEBUG is active.
#[inline]
fn debug_enabled() -> bool {
    matches!(DEBUG_TX.get(), Some(Some(_)))
}

/// Describe the currently focused (foreground) window: class name + PID. Uses
/// only non-blocking calls — notably NOT GetWindowTextW, which sends WM_GETTEXT
/// and could block the hook thread if the target window is busy.
fn fg_window_desc() -> String {
    unsafe {
        let hwnd = GetForegroundWindow();
        let mut buf = [0u16; 128];
        let n = GetClassNameW(hwnd, &mut buf);
        let class = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        let mut pid = 0u32;
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        format!("hwnd=0x{:X} class='{}' pid={}", hwnd.0 as usize, class, pid)
    }
}

/// Hot-path log: a cheap no-op unless CLX_DEBUG enabled the background writer.
/// Safe to call from the keyboard-hook callback — never blocks on disk.
#[inline]
pub fn debug_log(msg: &str) {
    if let Some(Some(tx)) = DEBUG_TX.get() {
        let _ = tx.send(msg.to_string());
    }
}

/// Synchronous, always-on log for rare critical events (panics) where we want
/// the record on disk even if the async writer isn't up. Not for the hot path.
pub fn debug_log_sync(msg: &str) {
    use std::io::Write as _;
    if let Some(path) = log_path() {
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let _ = writeln!(f, "{}", msg);
        }
    }
}

/// Stable crash-log path under `%LOCALAPPDATA%\CapsLockX\crash.log`.
///
/// Unlike `capslockx_hook.log` (which lives in `%TEMP%` and gets wiped by Disk
/// Cleanup / Storage Sense), this survives so a post-mortem days later still has
/// the panic message + location. A 12-day-uptime abort on 2026-08-01 was lost
/// precisely because the only record was the TEMP hook log, which was gone by
/// the time anyone looked.
fn crash_log_path() -> Option<std::path::PathBuf> {
    std::env::var("LOCALAPPDATA").ok().map(|base| {
        std::path::PathBuf::from(base)
            .join("CapsLockX")
            .join("crash.log")
    })
}

/// Append a critical (crash/panic) record to the durable crash log. Best-effort,
/// synchronous, and allocation-light — safe to call from a panic hook.
pub fn crash_log_sync(msg: &str) {
    use std::io::Write as _;
    if let Some(path) = crash_log_path() {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let _ = writeln!(f, "{}", msg);
        }
    }
    // Mirror to the TEMP hook log too, so a single `clx` session's story stays
    // in one place while it lasts.
    debug_log_sync(msg);
}

#[inline(always)]
unsafe fn call_next(n_code: i32, w_param: WPARAM, l_param: LPARAM) -> LRESULT {
    // The handle argument is ignored since NT; passing whichever generation's
    // handle happens to be stored would only invite confusion.
    CallNextHookEx(None, n_code, w_param, l_param)
}
