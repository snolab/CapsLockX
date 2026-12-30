//! Preferences window using WKWebView via raw Objective-C FFI.
//!
//! Creates an NSWindow containing a WKWebView that loads an embedded HTML
//! preferences UI. Communication between JS and Rust uses
//! WKScriptMessageHandler (webkit.messageHandlers.clx.postMessage).

use std::ffi::{c_void, CString};
use std::ptr;
use std::sync::atomic::{AtomicI32, AtomicPtr, Ordering};
use std::sync::Once;

use crate::hook::ENGINE;
use crate::{config_store, permission};
use block2::RcBlock;
use capslockx_core::access::Allowed;
use objc2::runtime::AnyObject;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationOptions, NSApplicationActivationPolicy,
    NSRunningApplication, NSWindowWillCloseNotification, NSWorkspace,
    NSWorkspaceDidActivateApplicationNotification,
};
use objc2_foundation::NSNotificationCenter;

// ── Embedded HTML ────────────────────────────────────────────────────────────

static PREFS_HTML: &str = include_str!("prefs_html.html");

// ── Global window reference (to prevent deallocation and reuse) ──────────────

static PREFS_WINDOW: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
static WEBVIEW_REF: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());

/// Tell the page whether `? ocr` may capture the screen, first asking macOS for
/// the permission if `ask`. Off the main thread: that one runs the event tap,
/// and a wait here would be a wait for every key.
pub fn report_screen_recording(ask: bool) {
    std::thread::spawn(move || {
        let granted = crate::screen_read::may_capture();
        let next = (ask && !granted).then(crate::permission::request_screen_recording);
        let state = serde_json::json!({ "granted": granted, "next": next });
        crate::permission::on_main(move |_| {
            if !WEBVIEW_REF.load(Ordering::Acquire).is_null() {
                unsafe { eval_js(&format!("window.handleScreenRecording({state})")) };
            }
        });
    });
}

/// Tell the page, if it is there, what programs may do now. Main thread.
pub fn show_clx_do(allowed: Allowed) {
    if !WEBVIEW_REF.load(Ordering::Acquire).is_null() {
        let state: serde_json::Map<_, _> = allowed
            .switches()
            .map(|(key, on)| (key.to_owned(), on.into()))
            .into_iter()
            .collect();
        let state = serde_json::Value::from(state);
        unsafe {
            eval_js(&format!(
                "window.handleClxDo && window.handleClxDo({state})"
            ))
        };
    }
}

/// Tell the page whether voice input can work, and install otoji first if the user has asked
/// for that.
pub fn report_voice(install: bool) {
    std::thread::spawn(move || {
        let state = voice_state(install);
        crate::permission::on_main(move |_| {
            if !WEBVIEW_REF.load(Ordering::Acquire).is_null() {
                unsafe { eval_js(&format!("window.handleVoice({state})")) };
            }
        });
    });
}

/// Not on the main thread: this starts programs.
#[cfg(feature = "full")]
pub fn voice_state(install: bool) -> serde_json::Value {
    use capslockx_core::modules::voice_otoji::tray_program;
    use capslockx_core::modules::voice_setup::{State, VoiceSetup};
    let setup = VoiceSetup::shared();
    if install {
        let platform: std::sync::Arc<dyn capslockx_core::Platform> =
            std::sync::Arc::new(crate::output::MacPlatform);
        setup.install(&platform);
    }
    let found = setup.look();
    match (setup.state(), found) {
        (State::Installing, _) => serde_json::json!({ "state": "installing" }),
        (_, Ok(otoji)) => serde_json::json!({
            "state": "ready", "program": otoji, "has_settings": tray_program(&otoji).is_some(),
        }),
        (_, Err(megabytes)) => serde_json::json!({ "state": "missing", "megabytes": megabytes }),
    }
}

/// The portable edition has no voice input.
#[cfg(not(feature = "full"))]
pub fn voice_state(_install: bool) -> serde_json::Value {
    serde_json::Value::Null
}

/// Serialize hotkey saves with preferences UI work on the main queue. Read the
/// latest engine value there, so rapid toggles cannot persist out of order.
pub fn save_arrange_preference() {
    extern "C" {
        static _dispatch_main_q: c_void;
        fn dispatch_async_f(queue: *mut c_void, ctx: *mut c_void, work: extern "C" fn(*mut c_void));
    }
    extern "C" fn save(_ctx: *mut c_void) {
        let side_by_side = ENGINE.get_config().window_arrange_side_by_side;
        let mut change = serde_json::Map::new();
        change.insert("window_arrange_side_by_side".into(), side_by_side.into());
        if let Err(e) = config_store::save_changes(&change) {
            eprintln!("[CLX] prefs: arrange mode not saved: {e}");
        }
        unsafe {
            eval_js(&format!("window.handleArrangePreference({side_by_side})"));
        }
    }
    unsafe {
        dispatch_async_f(
            std::ptr::addr_of!(_dispatch_main_q) as *mut c_void,
            ptr::null_mut(),
            save,
        );
    }
}

// ── Objective-C runtime FFI ──────────────────────────────────────────────────

extern "C" {
    fn objc_getClass(name: *const std::ffi::c_char) -> *mut c_void;
    fn objc_getProtocol(name: *const std::ffi::c_char) -> *mut c_void;
    fn objc_allocateClassPair(
        superclass: *mut c_void,
        name: *const std::ffi::c_char,
        extra_bytes: usize,
    ) -> *mut c_void;
    fn objc_registerClassPair(cls: *mut c_void);
    fn class_addMethod(
        cls: *mut c_void,
        sel: *mut c_void,
        imp: *const c_void,
        types: *const std::ffi::c_char,
    ) -> bool;
    fn class_addProtocol(cls: *mut c_void, protocol: *mut c_void) -> bool;
    fn sel_registerName(name: *const std::ffi::c_char) -> *mut c_void;
    fn objc_msgSend(receiver: *mut c_void, sel: *mut c_void, ...) -> *mut c_void;
}

/// Helper: create an Objective-C selector.
unsafe fn sel(name: &[u8]) -> *mut c_void {
    sel_registerName(name.as_ptr() as *const _)
}

/// Helper: get an Objective-C class by name.
unsafe fn cls(name: &[u8]) -> *mut c_void {
    objc_getClass(name.as_ptr() as *const _)
}

/// Helper: send a zero-arg message returning id.
unsafe fn msg0(obj: *mut c_void, sel: *mut c_void) -> *mut c_void {
    let f: extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
        std::mem::transmute(objc_msgSend as *const ());
    f(obj, sel)
}

/// Helper: send a one-arg (id) message returning id.
unsafe fn msg1(obj: *mut c_void, sel: *mut c_void, arg: *mut c_void) -> *mut c_void {
    let f: extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> *mut c_void =
        std::mem::transmute(objc_msgSend as *const ());
    f(obj, sel, arg)
}

/// Helper: send a two-arg (id, id) message returning id.
#[allow(dead_code)]
unsafe fn msg2(obj: *mut c_void, sel: *mut c_void, a: *mut c_void, b: *mut c_void) -> *mut c_void {
    let f: extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *mut c_void) -> *mut c_void =
        std::mem::transmute(objc_msgSend as *const ());
    f(obj, sel, a, b)
}

/// Create an NSString from a Rust string slice.
unsafe fn nsstring(s: &str) -> *mut c_void {
    let cls_str = cls(b"NSString\0");
    let sel_utf8 = sel(b"stringWithUTF8String:\0");
    let cstr = CString::new(s).unwrap();
    let f: extern "C" fn(*mut c_void, *mut c_void, *const std::ffi::c_char) -> *mut c_void =
        std::mem::transmute(objc_msgSend as *const ());
    f(cls_str, sel_utf8, cstr.as_ptr())
}

/// Extract UTF-8 string from an NSString.
unsafe fn nsstring_to_string(ns: *mut c_void) -> Option<String> {
    if ns.is_null() {
        return None;
    }
    let sel_utf8 = sel(b"UTF8String\0");
    let f: extern "C" fn(*mut c_void, *mut c_void) -> *const std::ffi::c_char =
        std::mem::transmute(objc_msgSend as *const ());
    let cstr = f(ns, sel_utf8);
    if cstr.is_null() {
        return None;
    }
    Some(
        std::ffi::CStr::from_ptr(cstr)
            .to_string_lossy()
            .into_owned(),
    )
}

// ── NSRect for FFI ───────────────────────────────────────────────────────────

#[repr(C)]
#[derive(Clone, Copy)]
struct NSRect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

// ── WKScriptMessageHandler callback ──────────────────────────────────────────

/// The IMP for `userContentController:didReceiveScriptMessage:`.
/// Signature: void callback(id self, SEL _cmd, id userContentController, id message)
unsafe extern "C" fn handle_script_message(
    _this: *mut c_void,
    _cmd: *mut c_void,
    _controller: *mut c_void,
    message: *mut c_void,
) {
    eprintln!("[CLX] prefs: received script message from JS");

    // message.body is an NSString (we send JSON strings from JS)
    let body = msg0(message, sel(b"body\0"));
    let body_str = match nsstring_to_string(body) {
        Some(s) => s,
        None => {
            eprintln!("[CLX] prefs: failed to extract message body");
            return;
        }
    };

    // Never log the body: `set_config` carries the API keys.

    // Parse JSON
    let parsed: serde_json::Value = match serde_json::from_str(&body_str) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("[CLX] prefs: JSON parse error: {}", e);
            return;
        }
    };

    let cmd = parsed.get("cmd").and_then(|v| v.as_str()).unwrap_or("");

    match cmd {
        "get_config" => {
            eprintln!("[CLX] prefs: get_config called");
            // Load from disk so all fields (including ones not in ClxConfig
            // such as translate_*) survive the round-trip.
            let full = config_store::load_to_show();
            let json = serde_json::to_string(&full).unwrap_or_default();

            // Escape single quotes and backslashes for JS string literal
            let escaped = json.replace('\\', "\\\\").replace('\'', "\\'");
            let js = format!("window.handleGetConfig('{}')", escaped);

            eval_js(&js);
        }
        "set_config" => {
            eprintln!("[CLX] prefs: set_config called");
            // The page sends only the settings it shows.
            if let Some(changes) = parsed.get("cfg").and_then(|v| v.as_object()) {
                let sees = |allowed: Allowed| (allowed.read, allowed.capture);
                let before = sees(config_store::clx_do());
                match config_store::save_changes(changes) {
                    Ok(mut full) => {
                        let now = sees(config_store::clx_do());
                        if (now.0 && !before.0) || (now.1 && !before.1) {
                            report_screen_recording(true);
                        }
                        // otoji owns the voice settings, here as at the start.
                        if let Some(ov) = config_store::load_otoji_voice_override() {
                            config_store::apply_otoji_override(&mut full, &ov);
                        }
                        crate::output::set_cycle_order(&full.window_cycle_order);
                        crate::output::set_arrange_order(&full.window_arrange_order);
                        crate::hook::reapply_translate_env(&full);
                        let clx_cfg = full.into_clx_config();
                        ENGINE.update_config(clx_cfg);
                        eprintln!("[CLX] prefs: config saved and applied");
                        eval_js("window.handleSetConfig('{}')");
                    }
                    Err(e) => {
                        eprintln!("[CLX] prefs: config not saved: {e}");
                        eval_js(&format!("window.handleSaveError('{e}')"));
                        // A box that was clicked now has to show what counts.
                        show_clx_do(config_store::clx_do());
                    }
                }
                crate::tray::show_clx_do(config_store::clx_do());
            }
        }
        "screen_recording_status" => report_screen_recording(false),
        "request_screen_recording" => report_screen_recording(true),
        "voice_state" => report_voice(false),
        "install_otoji" => report_voice(true),
        "close" => {
            close_preferences();
        }
        "open_otoji_settings" => {
            open_otoji_settings();
        }
        "open_setup" => {
            crate::setup::open();
        }
        "open_agents" => {
            crate::agents::open();
        }
        _ if crate::setup::handle(cmd, &parsed) => {}
        _ if crate::agents::handle(cmd, &parsed) => {}
        _ => {
            eprintln!("[CLX] prefs: unknown command: {}", cmd);
        }
    }
}

/// Open the settings of otoji. Its tray shows them on SIGUSR1, and is started if it does
/// not run. Not on the main thread, which also handles the keys.
fn open_otoji_settings() {
    use capslockx_core::modules::voice_otoji::{ensure_tray_running, tray_pid};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;
    static OPENING: AtomicBool = AtomicBool::new(false);
    if OPENING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        let mut tray = tray_pid();
        if tray.is_none() {
            let otoji = capslockx_core::modules::otoji_files::find().unwrap_or_default();
            ensure_tray_running(&otoji);
            tray = (0..10).find_map(|_| {
                std::thread::sleep(Duration::from_millis(300));
                tray_pid()
            });
            // Until it listens for the signal, the signal would end it.
            std::thread::sleep(Duration::from_millis(700));
        }
        match tray {
            Some(pid) => {
                unsafe { libc::kill(pid, libc::SIGUSR1) };
            }
            None => eprintln!("[CLX] prefs: otoji-tray did not start"),
        }
        OPENING.store(false, Ordering::SeqCst);
    });
}

/// Evaluate JavaScript on the preferences page. Main thread.
unsafe fn eval_js(js: &str) {
    eval_js_in(WEBVIEW_REF.load(Ordering::Acquire), js);
}

/// Evaluate JavaScript in a web view. Main thread.
pub unsafe fn eval_js_in(webview: *mut c_void, js: &str) {
    if webview.is_null() {
        eprintln!("[CLX] prefs: eval_js called but webview is null");
        return;
    }

    let js_str = nsstring(js);
    let sel_eval = sel(b"evaluateJavaScript:completionHandler:\0");
    let f: extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *mut c_void) -> *mut c_void =
        std::mem::transmute(objc_msgSend as *const ());
    f(webview, sel_eval, js_str, ptr::null_mut());
}

// ── Runtime class registration ───────────────────────────────────────────────

/// Class name for the message handler — must be unique and only registered once.
static HANDLER_CLASS_REGISTERED: std::sync::Once = std::sync::Once::new();
static HANDLER_CLASS_NAME: &[u8] = b"CLXScriptMessageHandler\0";

/// Class name for the prefs action target.
static ACTION_CLASS_REGISTERED: std::sync::Once = std::sync::Once::new();
static ACTION_CLASS_NAME: &[u8] = b"CLXPrefsActionTarget\0";

/// Register the CLXScriptMessageHandler class at runtime (once).
unsafe fn ensure_handler_class() {
    HANDLER_CLASS_REGISTERED.call_once(|| {
        let superclass = cls(b"NSObject\0");
        let new_cls =
            objc_allocateClassPair(superclass, HANDLER_CLASS_NAME.as_ptr() as *const _, 0);
        if new_cls.is_null() {
            eprintln!("[CLX] prefs: failed to allocate CLXScriptMessageHandler class");
            return;
        }

        // Add WKScriptMessageHandler protocol
        let protocol = objc_getProtocol(b"WKScriptMessageHandler\0".as_ptr() as *const _);
        if !protocol.is_null() {
            class_addProtocol(new_cls, protocol);
        }

        // Add the method: userContentController:didReceiveScriptMessage:
        let sel_method = sel(b"userContentController:didReceiveScriptMessage:\0");
        let added = class_addMethod(
            new_cls,
            sel_method,
            handle_script_message as *const c_void,
            b"v@:@@\0".as_ptr() as *const _,
        );
        if !added {
            eprintln!("[CLX] prefs: failed to add method to CLXScriptMessageHandler");
        }

        objc_registerClassPair(new_cls);
        eprintln!("[CLX] prefs: registered CLXScriptMessageHandler class");
    });
}

/// Callback for the "Preferences..." menu action target.
unsafe extern "C" fn action_open_prefs(
    _this: *mut c_void,
    _cmd: *mut c_void,
    _sender: *mut c_void,
) {
    open_preferences();
}

/// Action handler for "Voice Recordings" menu item — open the folder of otoji, which keeps
/// them, in Finder.
unsafe extern "C" fn action_open_voice_folder(
    _this: *mut c_void,
    _cmd: *mut c_void,
    _sender: *mut c_void,
) {
    eprintln!("[CLX] opening voice recordings folder");
    let dir = capslockx_core::modules::voice_otoji::otoji_data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::process::Command::new("open").arg(&dir).spawn();
}

/// Action handler for "Microphone Mode…" menu item — opens the system mic mode picker.
unsafe extern "C" fn action_show_mic_picker(
    _this: *mut c_void,
    _cmd: *mut c_void,
    _sender: *mut c_void,
) {
    crate::mic_mode::show_microphone_mode_picker();
}

/// Action handler for the "Troubleshooting…" menu item.
unsafe extern "C" fn action_troubleshoot(
    _this: *mut c_void,
    _cmd: *mut c_void,
    _sender: *mut c_void,
) {
    crate::tray::troubleshoot();
}

/// Action handler for the "Connect an Agent…" menu item.
unsafe extern "C" fn action_connect_agent(
    _this: *mut c_void,
    _cmd: *mut c_void,
    _sender: *mut c_void,
) {
    crate::agents::open();
}

/// Action handler for the menu item that turns off everything programs may do.
unsafe extern "C" fn action_turn_off_clx_do(
    _this: *mut c_void,
    _cmd: *mut c_void,
    _sender: *mut c_void,
) {
    let saved = config_store::turn_off_clx_do(crate::tray::clx_do());
    crate::tray::show_clx_do(config_store::clx_do());
    if let Err(e) = saved {
        eprintln!("[CLX] clx-do is off, but that was not saved: {e}");
        crate::tray::tell(
            "clx-do is off only until CapsLockX restarts",
            &format!("The settings could not be saved: {e}"),
        );
    }
}

/// Action handler for "Launch at Login" checkbox menu item — toggles the
/// LaunchAgent and refreshes the checkmark.
unsafe extern "C" fn action_toggle_launch_at_login(
    _this: *mut c_void,
    _cmd: *mut c_void,
    _sender: *mut c_void,
) {
    let now_enabled = crate::launch_at_login::toggle();
    eprintln!("[CLX] launch-at-login: toggled to {}", now_enabled);
    crate::tray::refresh_login_item();
}

/// Action handler for "Restart" menu item — spawn new process and exit.
/// Using spawn+exit instead of execv so macOS properly cleans up the old
/// NSStatusItem (execv leaves a ghost/transparent icon in the menu bar).
unsafe extern "C" fn action_restart(_this: *mut c_void, _cmd: *mut c_void, _sender: *mut c_void) {
    eprintln!("[CLX] restart requested via tray menu");
    let exe = std::env::current_exe().unwrap_or_default();
    let args: Vec<String> = std::env::args().collect();
    // Give the child dups of OUR fd 1 (the real log file) for both stdout and
    // stderr. Inheriting stderr directly would hand the child the log-tee pipe
    // (see main.rs), whose reader thread dies when this process exits — the
    // child then deadlocks on eprintln! once the 64KB pipe buffer fills.
    use std::os::unix::io::FromRawFd;
    extern "C" {
        fn dup(fd: i32) -> i32;
    }
    let child_out = unsafe { dup(1) };
    let child_err = unsafe { dup(1) };
    let stdout = if child_out >= 0 {
        unsafe { std::process::Stdio::from_raw_fd(child_out) }
    } else {
        std::process::Stdio::inherit()
    };
    let stderr = if child_err >= 0 {
        unsafe { std::process::Stdio::from_raw_fd(child_err) }
    } else {
        std::process::Stdio::inherit()
    };
    match std::process::Command::new(&exe)
        .args(&args[1..])
        .stdin(std::process::Stdio::null())
        .stdout(stdout)
        .stderr(stderr)
        .spawn()
    {
        Ok(child) => {
            eprintln!("[CLX] restart: spawned new instance pid={}", child.id());
            // Exit cleanly so the OS removes the old NSStatusItem.
            std::process::exit(0);
        }
        Err(e) => {
            eprintln!("[CLX] restart: spawn failed ({})", e);
        }
    }
}

/// Register the CLXPrefsActionTarget class at runtime (once).
unsafe fn ensure_action_class() {
    ACTION_CLASS_REGISTERED.call_once(|| {
        let superclass = cls(b"NSObject\0");
        let new_cls = objc_allocateClassPair(superclass, ACTION_CLASS_NAME.as_ptr() as *const _, 0);
        if new_cls.is_null() {
            eprintln!("[CLX] prefs: failed to allocate CLXPrefsActionTarget class");
            return;
        }

        let sel_method = sel(b"openPrefs:\0");
        let added = class_addMethod(
            new_cls,
            sel_method,
            action_open_prefs as *const c_void,
            b"v@:@\0".as_ptr() as *const _,
        );
        if !added {
            eprintln!("[CLX] prefs: failed to add openPrefs: method");
        }

        let sel_restart = sel(b"restartApp:\0");
        let added = class_addMethod(
            new_cls,
            sel_restart,
            action_restart as *const c_void,
            b"v@:@\0".as_ptr() as *const _,
        );
        if !added {
            eprintln!("[CLX] prefs: failed to add restartApp: method");
        }

        let sel_voice = sel(b"openVoiceFolder:\0");
        let added = class_addMethod(
            new_cls,
            sel_voice,
            action_open_voice_folder as *const c_void,
            b"v@:@\0".as_ptr() as *const _,
        );
        if !added {
            eprintln!("[CLX] prefs: failed to add openVoiceFolder: method");
        }

        let sel_login = sel(b"toggleLaunchAtLogin:\0");
        let added = class_addMethod(
            new_cls,
            sel_login,
            action_toggle_launch_at_login as *const c_void,
            b"v@:@\0".as_ptr() as *const _,
        );
        if !added {
            eprintln!("[CLX] prefs: failed to add toggleLaunchAtLogin: method");
        }

        let sel_mic = sel(b"showMicPicker:\0");
        let added = class_addMethod(
            new_cls,
            sel_mic,
            action_show_mic_picker as *const c_void,
            b"v@:@\0".as_ptr() as *const _,
        );
        if !added {
            eprintln!("[CLX] prefs: failed to add showMicPicker: method");
        }

        let added = class_addMethod(
            new_cls,
            sel(b"turnOffClxDo:\0"),
            action_turn_off_clx_do as *const c_void,
            b"v@:@\0".as_ptr() as *const _,
        );
        if !added {
            eprintln!("[CLX] prefs: failed to add turnOffClxDo: method");
        }

        let added = class_addMethod(
            new_cls,
            sel(b"connectAgent:\0"),
            action_connect_agent as *const c_void,
            b"v@:@\0".as_ptr() as *const _,
        );
        if !added {
            eprintln!("[CLX] prefs: failed to add connectAgent: method");
        }

        let sel_help = sel(b"troubleshoot:\0");
        let added = class_addMethod(
            new_cls,
            sel_help,
            action_troubleshoot as *const c_void,
            b"v@:@\0".as_ptr() as *const _,
        );
        if !added {
            eprintln!("[CLX] prefs: failed to add troubleshoot: method");
        }

        objc_registerClassPair(new_cls);
        eprintln!("[CLX] prefs: registered CLXPrefsActionTarget class");
    });
}

// ── Global action target instance (must stay alive) ──────────────────────────

static ACTION_TARGET: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());

/// Get or create the action target singleton.
pub unsafe fn get_action_target() -> *mut c_void {
    let existing = ACTION_TARGET.load(Ordering::Acquire);
    if !existing.is_null() {
        return existing;
    }

    ensure_action_class();

    let handler_cls = cls(ACTION_CLASS_NAME);
    if handler_cls.is_null() {
        eprintln!("[CLX] prefs: CLXPrefsActionTarget class not found");
        return ptr::null_mut();
    }
    let instance = msg0(msg0(handler_cls, sel(b"alloc\0")), sel(b"init\0"));
    msg0(instance, sel(b"retain\0"));
    ACTION_TARGET.store(instance, Ordering::Release);
    instance
}

// ── Public API ───────────────────────────────────────────────────────────────

/// Create and show the preferences window, or bring it to front if already open.
/// Check if prefs window is currently visible.
fn is_prefs_visible() -> bool {
    unsafe { is_visible(PREFS_WINDOW.load(Ordering::Acquire)) }
}

/// Main thread, as all that asks a window something.
pub unsafe fn is_visible(window: *mut c_void) -> bool {
    is(window, b"isVisible\0")
}

/// Also while it is only in the Dock, from where the user can get it back.
pub unsafe fn is_open(window: *mut c_void) -> bool {
    is_visible(window) || is(window, b"isMiniaturized\0")
}

/// It is in front, and gets the keys.
pub unsafe fn has_the_focus(window: *mut c_void) -> bool {
    is(window, b"isKeyWindow\0")
}

unsafe fn is(window: *mut c_void, question: &[u8]) -> bool {
    let f: extern "C" fn(*mut c_void, *mut c_void) -> bool =
        std::mem::transmute(objc_msgSend as *const ());
    !window.is_null() && f(window, sel(question))
}

/// Close the prefs window (hide it).
pub fn close_preferences() {
    unsafe {
        let existing = PREFS_WINDOW.load(Ordering::Acquire);
        if !existing.is_null() {
            eprintln!("[CLX] prefs: closing window");
            hide_window(existing);
        }
    }
}

pub fn open_preferences() {
    eprintln!("[CLX] prefs: open_preferences called");

    unsafe {
        // If window already exists, toggle visibility.
        let existing = PREFS_WINDOW.load(Ordering::Acquire);
        if !existing.is_null() {
            if is_prefs_visible() {
                eprintln!("[CLX] prefs: toggling off (closing)");
                close_preferences();
                return;
            }

            eprintln!("[CLX] prefs: reusing existing window");
            show_window(existing);

            // Reload config into the webview
            let full = config_store::load_to_show();
            let json = serde_json::to_string(&full).unwrap_or_default();
            let escaped = json.replace('\\', "\\\\").replace('\'', "\\'");
            let js = format!("window.handleGetConfig('{}')", escaped);
            eval_js(&js);
            return;
        }

        eprintln!("[CLX] prefs: creating new preferences window");

        let Some((window, webview)) =
            web_window(PREFS_HTML, "CapsLockX Preferences", 560.0, 640.0, true)
        else {
            return;
        };
        WEBVIEW_REF.store(webview, Ordering::Release);
        PREFS_WINDOW.store(window, Ordering::Release);
        show_window(window);

        eprintln!("[CLX] prefs: preferences window opened successfully");
    }
}

/// A hidden window with a page in it, which talks to `handle_script_message`.
/// Returns the window and its web view. Main thread.
pub unsafe fn web_window(
    html: &str,
    title: &str,
    width: f64,
    height: f64,
    closable: bool,
) -> Option<(*mut c_void, *mut c_void)> {
    // Ensure the message handler class is registered.
    ensure_handler_class();

    // 1. Create WKWebViewConfiguration
    let wk_config_cls = cls(b"WKWebViewConfiguration\0");
    if wk_config_cls.is_null() {
        eprintln!("[CLX] prefs: WKWebViewConfiguration class not found (WebKit not linked?)");
        return None;
    }
    let wk_config = msg0(msg0(wk_config_cls, sel(b"alloc\0")), sel(b"init\0"));
    if wk_config.is_null() {
        eprintln!("[CLX] prefs: failed to create WKWebViewConfiguration");
        return None;
    }

    // 2. Get userContentController
    let ucc = msg0(wk_config, sel(b"userContentController\0"));
    if ucc.is_null() {
        eprintln!("[CLX] prefs: failed to get userContentController");
        return None;
    }

    // 3. Create message handler instance
    let handler_cls = cls(HANDLER_CLASS_NAME);
    if handler_cls.is_null() {
        eprintln!("[CLX] prefs: CLXScriptMessageHandler class not found after registration");
        return None;
    }
    let handler = msg0(msg0(handler_cls, sel(b"alloc\0")), sel(b"init\0"));
    if handler.is_null() {
        eprintln!("[CLX] prefs: failed to create message handler instance");
        return None;
    }

    // 4. [ucc addScriptMessageHandler:handler name:@"clx"]
    let name = nsstring("clx");
    let sel_add = sel(b"addScriptMessageHandler:name:\0");
    let f: extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *mut c_void) -> *mut c_void =
        std::mem::transmute(objc_msgSend as *const ());
    f(ucc, sel_add, handler, name);

    // 5. Create WKWebView with frame and configuration
    let rect = NSRect {
        x: 0.0,
        y: 0.0,
        w: width,
        h: height,
    };
    let wk_view_cls = cls(b"WKWebView\0");
    if wk_view_cls.is_null() {
        eprintln!("[CLX] prefs: WKWebView class not found");
        return None;
    }
    let wk_alloc = msg0(wk_view_cls, sel(b"alloc\0"));
    let sel_init_frame = sel(b"initWithFrame:configuration:\0");
    let webview: *mut c_void = {
        let f: extern "C" fn(*mut c_void, *mut c_void, NSRect, *mut c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
        f(wk_alloc, sel_init_frame, rect, wk_config)
    };
    if webview.is_null() {
        eprintln!("[CLX] prefs: failed to create WKWebView");
        return None;
    }

    eprintln!("[CLX] prefs: WKWebView created");

    // 6. Load HTML string
    let html_ns = nsstring(html);
    let sel_load = sel(b"loadHTMLString:baseURL:\0");
    let f: extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *mut c_void) -> *mut c_void =
        std::mem::transmute(objc_msgSend as *const ());
    f(webview, sel_load, html_ns, ptr::null_mut());

    // 7. Create NSWindow
    // NSWindowStyleMaskTitled = 1, Closable = 2, Miniaturizable = 4, Resizable = 8
    let style_mask: u64 = if closable { 1 | 2 | 4 | 8 } else { 1 };
    let backing: u64 = 2; // NSBackingStoreBuffered
    let window_cls = cls(b"NSWindow\0");
    let window_alloc = msg0(window_cls, sel(b"alloc\0"));
    let sel_init_window = sel(b"initWithContentRect:styleMask:backing:defer:\0");
    let window: *mut c_void = {
        let f: extern "C" fn(*mut c_void, *mut c_void, NSRect, u64, u64, bool) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
        f(
            window_alloc,
            sel_init_window,
            rect,
            style_mask,
            backing,
            false,
        )
    };
    if window.is_null() {
        eprintln!("[CLX] prefs: failed to create NSWindow");
        return None;
    }

    // 8. Configure window
    let title = nsstring(title);
    msg1(window, sel(b"setTitle:\0"), title);
    msg1(window, sel(b"setContentView:\0"), webview);
    msg0(window, sel(b"center\0"));

    // setReleasedWhenClosed:NO — prevent deallocation when user clicks close
    let f_set_bool: extern "C" fn(*mut c_void, *mut c_void, bool) =
        std::mem::transmute(objc_msgSend as *const ());
    f_set_bool(window, sel(b"setReleasedWhenClosed:\0"), false);

    // Retain the window
    msg0(window, sel(b"retain\0"));

    // For its close button. The center keeps the observer.
    let closes = RcBlock::new(|_| permission::on_main(give_the_focus_back));
    NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
        Some(NSWindowWillCloseNotification),
        (window as *const AnyObject).as_ref(),
        None,
        &closes,
    );
    Some((window, webview))
}

/// The app that was in front last, other than clx, by the number of its process.
static BEFORE: AtomicI32 = AtomicI32::new(0);

/// Keeps `BEFORE` right from now on: the user can go to other apps while a window is open.
fn watch_the_front() {
    fn look() {
        let front = NSWorkspace::sharedWorkspace().frontmostApplication();
        let front = front.map(|app| app.processIdentifier());
        if let Some(other) = front.filter(|pid| *pid != std::process::id() as i32) {
            BEFORE.store(other, Ordering::Relaxed);
        }
    }
    static WATCHES: Once = Once::new();
    look();
    WATCHES.call_once(|| {
        let changes = RcBlock::new(|_| look());
        // SAFETY: the name is a constant of the system. The center keeps the observer.
        unsafe {
            let center = NSWorkspace::sharedWorkspace().notificationCenter();
            center.addObserverForName_object_queue_usingBlock(
                Some(NSWorkspaceDidActivateApplicationNotification),
                None,
                None,
                &changes,
            );
        }
    });
}

/// macOS leaves the focus with clx when its last window goes, and then all keys go nowhere.
fn give_the_focus_back(mtm: MainThreadMarker) {
    let clx = NSApplication::sharedApplication(mtm);
    if !clx.isActive() || clx.keyWindow().is_some() {
        return;
    }
    let app = NSRunningApplication::runningApplicationWithProcessIdentifier;
    let before = app(BEFORE.load(Ordering::Relaxed));
    // One that lives in the menu bar may have no window any more.
    let before =
        before.filter(|app| app.activationPolicy() == NSApplicationActivationPolicy::Regular);
    let next = before.or_else(|| app(crate::screen_read::next_program()?));
    if let Some(app) = next {
        app.activateWithOptions(NSApplicationActivationOptions::empty());
    }
}

/// Bring a window to the front, and clx with it.
pub unsafe fn show_window(window: *mut c_void) {
    if window.is_null() {
        return;
    }
    watch_the_front();
    msg1(window, sel(b"makeKeyAndOrderFront:\0"), ptr::null_mut());
    let nsapp = msg0(cls(b"NSApplication\0"), sel(b"sharedApplication\0"));
    let f_activate: extern "C" fn(*mut c_void, *mut c_void, i64) -> bool =
        std::mem::transmute(objc_msgSend as *const ());
    f_activate(nsapp, sel(b"activateIgnoringOtherApps:\0"), 1);
}

/// Takes a window away, and the app goes on that was in front before.
pub unsafe fn hide_window(window: *mut c_void) {
    if !window.is_null() {
        msg1(window, sel(b"orderOut:\0"), ptr::null_mut());
        permission::on_main(give_the_focus_back);
    }
}
