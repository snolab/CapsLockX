//! macOS menu bar (NSStatusBar) tray icon using raw Objective-C FFI.
//!
//! Provides a status-bar icon that toggles between white (inactive) and blue
//! (CapsLockX active), plus a "Quit" menu item.

use crate::hook::Hook;
use capslockx_core::access::Allowed;
use objc2::rc::Retained;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::Mutex;

// ── Icon data (compiled into the binary) ─────────────────────────────────────

static ICON_WHITE: &[u8] = include_bytes!("../../../../Data/XIconWhite.png");
static ICON_BLUE: &[u8] = include_bytes!("../../../../Data/XIconBlue.png");
/// With a dot, while programs may do something through `clx-do`. The white one is drawn,
/// see [`crate::marked_icon`].
static ICON_BLUE_MARKED: &[u8] = include_bytes!("../../../../Data/XIconBlueMarked.png");
/// In points.
const ICON_SIZE: f64 = 18.0;

// ── Global NSStatusItem reference ────────────────────────────────────────────

static STATUS_ITEM: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static HOOK_STATUS_ITEM: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static MIC_ITEM: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static LOGIN_ITEM: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static CLX_DO_ITEM: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

// ── What they show ───────────────────────────────────────────────────────────

/// CapsLockX mode is on.
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// What programs may do.
static CLX_DO: Mutex<Allowed> = Mutex::new(Allowed::NOTHING);

// ── Objective-C runtime FFI ──────────────────────────────────────────────────

extern "C" {
    fn objc_getClass(name: *const std::ffi::c_char) -> *mut c_void;
    fn sel_registerName(name: *const std::ffi::c_char) -> *mut c_void;
    fn objc_msgSend(receiver: *mut c_void, sel: *mut c_void, ...) -> *mut c_void;
    fn objc_allocateClassPair(
        superclass: *mut c_void,
        name: *const std::ffi::c_char,
        extra_bytes: usize,
    ) -> *mut c_void;
    fn class_addMethod(
        cls: *mut c_void,
        sel: *mut c_void,
        imp: *const c_void,
        types: *const u8,
    ) -> bool;
    fn class_addProtocol(cls: *mut c_void, protocol: *mut c_void) -> bool;
    fn objc_registerClassPair(cls: *mut c_void);
    fn objc_getProtocol(name: *const std::ffi::c_char) -> *mut c_void;
}

// NSRect return: on aarch64 macOS, small structs are returned in registers.
// We don't need objc_msgSend_stret for NSSize (only 2 f64s).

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
unsafe fn msg1_ptr(obj: *mut c_void, sel: *mut c_void, arg: *mut c_void) -> *mut c_void {
    let f: extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> *mut c_void =
        std::mem::transmute(objc_msgSend as *const ());
    f(obj, sel, arg)
}

/// Create an NSImage from raw PNG bytes, sized to 18x18 for the menu bar.
/// If `template` is true, the image adapts to dark/light menu bar colors.
unsafe fn nsimage_from_bytes(bytes: &[u8], template: bool) -> *mut c_void {
    // NSData *data = [NSData dataWithBytes:bytes length:len];
    let nsdata_cls = cls(b"NSData\0");
    let sel_data = sel(b"dataWithBytes:length:\0");
    let data: *mut c_void = {
        let f: extern "C" fn(*mut c_void, *mut c_void, *const u8, usize) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
        f(nsdata_cls, sel_data, bytes.as_ptr(), bytes.len())
    };
    if data.is_null() {
        eprintln!("[CLX] tray: failed to create NSData for icon");
        return std::ptr::null_mut();
    }

    // NSImage *img = [[NSImage alloc] initWithData:data];
    let nsimage_cls = cls(b"NSImage\0");
    let alloc = msg0(nsimage_cls, sel(b"alloc\0"));
    let img = msg1_ptr(alloc, sel(b"initWithData:\0"), data);
    if img.is_null() {
        eprintln!("[CLX] tray: failed to create NSImage from data");
        return std::ptr::null_mut();
    }

    // [img setSize:NSMakeSize(18, 18)];
    // NSSize is {f64, f64} — on aarch64 passed in registers.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct NSSize {
        width: f64,
        height: f64,
    }
    let size = NSSize {
        width: ICON_SIZE,
        height: ICON_SIZE,
    };
    let sel_set_size = sel(b"setSize:\0");
    let f: extern "C" fn(*mut c_void, *mut c_void, NSSize) =
        std::mem::transmute(objc_msgSend as *const ());
    f(img, sel_set_size, size);

    // setTemplate: makes the icon adapt to dark/light menu bar (only for monochrome icons)
    let sel_set_template = sel(b"setTemplate:\0");
    let f: extern "C" fn(*mut c_void, *mut c_void, bool) =
        std::mem::transmute(objc_msgSend as *const ());
    f(img, sel_set_template, template);

    img
}

/// The menu bar picture for one state, made once and kept for the whole run.
/// Null if it cannot be made. Main thread.
unsafe fn icon(active: bool, marked: bool) -> *mut c_void {
    static KEPT: [AtomicPtr<c_void>; 4] = [const { AtomicPtr::new(std::ptr::null_mut()) }; 4];
    let kept = &KEPT[usize::from(active) + 2 * usize::from(marked)];
    if kept.load(Ordering::Acquire).is_null() {
        // Only the plain white one is a template: the others have colours to show.
        let picture = match (active, marked) {
            (false, false) => nsimage_from_bytes(ICON_WHITE, true),
            (false, true) => crate::marked_icon::with_dot(ICON_WHITE, ICON_SIZE)
                .map_or(std::ptr::null_mut(), |drawn| {
                    Retained::into_raw(drawn).cast()
                }),
            (true, false) => nsimage_from_bytes(ICON_BLUE, false),
            (true, true) => nsimage_from_bytes(ICON_BLUE_MARKED, false),
        };
        kept.store(picture, Ordering::Release);
    }
    kept.load(Ordering::Acquire)
}

/// Put the picture for the present state on the icon. Main thread.
fn show_icon() {
    let marked = clx_do().any();
    unsafe {
        let item = STATUS_ITEM.load(Ordering::Acquire);
        let img = icon(ACTIVE.load(Ordering::Acquire), marked);
        if item.is_null() || img.is_null() {
            return;
        }
        let button = msg0(item, sel(b"button\0"));
        if !button.is_null() {
            msg1_ptr(button, sel(b"setImage:\0"), img);
        }
    }
}

/// Create an NSString from a Rust string slice.
unsafe fn nsstring(s: &str) -> *mut c_void {
    let cls_str = cls(b"NSString\0");
    let sel_utf8 = sel(b"stringWithUTF8String:\0");
    let cstr = std::ffi::CString::new(s).unwrap();
    let f: extern "C" fn(*mut c_void, *mut c_void, *const std::ffi::c_char) -> *mut c_void =
        std::mem::transmute(objc_msgSend as *const ());
    f(cls_str, sel_utf8, cstr.as_ptr())
}

// ── Launch-at-Login checkbox refresh ─────────────────────────────────────────

/// Sync the "Launch at Login" checkmark with the actual LaunchAgent state.
/// Safe to call from the main thread only (NSMenuItem is not thread-safe).
pub fn refresh_login_item() {
    unsafe {
        let item = LOGIN_ITEM.load(Ordering::Acquire);
        if item.is_null() {
            return;
        }
        let enabled = crate::launch_at_login::is_enabled();
        let f: extern "C" fn(*mut c_void, *mut c_void, i64) =
            std::mem::transmute(objc_msgSend as *const ());
        f(item, sel(b"setState:\0"), if enabled { 1 } else { 0 }); // NSControlStateValueOn/Off
    }
}

// ── Mic mode label refresh ───────────────────────────────────────────────────

/// Update the "Mic: …" menu item title to reflect the currently active mode.
/// Safe to call from the main thread only (NSMenuItem is not thread-safe).
fn refresh_mic_item() {
    unsafe {
        let item = MIC_ITEM.load(Ordering::Acquire);
        if item.is_null() {
            return;
        }
        let mode = crate::mic_mode::active_microphone_mode();
        let mode_name = match mode {
            0 => "Standard",
            1 => "Wide Spectrum",
            2 => "Voice Isolation",
            _ => "Unknown",
        };
        let title = format!("Mic: {mode_name}\u{2026}");
        let f: extern "C" fn(*mut c_void, *mut c_void, *mut c_void) =
            std::mem::transmute(objc_msgSend as *const ());
        f(item, sel(b"setTitle:\0"), nsstring(&title));
    }
}

/// Register a CLXMenuDelegate ObjC class with `menuWillOpen:` → refresh mic label.
/// Returns a freshly allocated and initialized delegate instance.
unsafe fn create_menu_delegate() -> *mut c_void {
    let nsobject_cls = cls(b"NSObject\0");
    if nsobject_cls.is_null() {
        return std::ptr::null_mut();
    }

    // Register the class only once (guard against double-registration).
    let existing = objc_getClass(b"CLXMenuDelegate\0".as_ptr() as *const _);
    let delegate_cls = if existing.is_null() {
        let new_cls =
            objc_allocateClassPair(nsobject_cls, b"CLXMenuDelegate\0".as_ptr() as *const _, 0);
        if new_cls.is_null() {
            return std::ptr::null_mut();
        }

        // menuWillOpen: — called on main thread before menu is shown.
        unsafe extern "C" fn menu_will_open(
            _this: *mut c_void,
            _cmd: *mut c_void,
            _menu: *mut c_void,
        ) {
            // The settings file can have been changed by hand.
            if keep_clx_do(crate::config_store::clx_do()) {
                crate::prefs::show_clx_do(clx_do());
            }
            refresh_clx_do_item();
            show_icon();
            show_hook_state();
            refresh_mic_item();
            refresh_login_item();
        }
        let proto = objc_getProtocol(b"NSMenuDelegate\0".as_ptr() as *const _);
        if !proto.is_null() {
            class_addProtocol(new_cls, proto);
        }
        class_addMethod(
            new_cls,
            sel(b"menuWillOpen:\0"),
            menu_will_open as *const c_void,
            b"v@:@\0".as_ptr(),
        );
        objc_registerClassPair(new_cls);
        new_cls
    } else {
        existing
    };

    // [[CLXMenuDelegate alloc] init]
    let obj = {
        let f: extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
        f(delegate_cls, sel(b"alloc\0"))
    };
    {
        let f: extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
        f(obj, sel(b"init\0"))
    }
}

// ── Public API ───────────────────────────────────────────────────────────────

/// Create the NSStatusItem with a white icon and a "Quit" menu.
///
/// Must be called on the main thread before entering the CFRunLoop.
pub fn setup_tray() {
    unsafe {
        // Ensure NSApplication is initialized (required for AppKit/NSStatusBar).
        let nsapp_cls = cls(b"NSApplication\0");
        let app = msg0(nsapp_cls, sel(b"sharedApplication\0"));

        // Set activation policy to Accessory (no dock icon, but allows menu bar).
        // NSApplicationActivationPolicyAccessory = 1
        let sel_policy = sel(b"setActivationPolicy:\0");
        let f: extern "C" fn(*mut c_void, *mut c_void, i64) -> bool =
            std::mem::transmute(objc_msgSend as *const ());
        f(app, sel_policy, 1); // Accessory

        // NSStatusBar *bar = [NSStatusBar systemStatusBar];
        let bar_cls = cls(b"NSStatusBar\0");
        let bar = msg0(bar_cls, sel(b"systemStatusBar\0"));
        if bar.is_null() {
            eprintln!("[CLX] tray: failed to get systemStatusBar");
            return;
        }

        // NSStatusItem *item = [bar statusItemWithLength:NSVariableStatusItemLength];
        // NSVariableStatusItemLength = -1.0
        let sel_item = sel(b"statusItemWithLength:\0");
        let item: *mut c_void = {
            let f: extern "C" fn(*mut c_void, *mut c_void, f64) -> *mut c_void =
                std::mem::transmute(objc_msgSend as *const ());
            f(bar, sel_item, -1.0_f64) // NSVariableStatusItemLength
        };
        if item.is_null() {
            eprintln!("[CLX] tray: failed to create NSStatusItem");
            return;
        }

        // Retain the item to prevent it from being deallocated.
        msg0(item, sel(b"retain\0"));
        STATUS_ITEM.store(item, Ordering::Release);

        keep_clx_do(crate::config_store::clx_do());
        show_icon();

        // ── Build menu ──────────────────────────────────────────────────────

        // NSMenu *menu = [[NSMenu alloc] init];
        let menu_cls = cls(b"NSMenu\0");
        let menu = msg0(msg0(menu_cls, sel(b"alloc\0")), sel(b"init\0"));

        let menuitem_cls = cls(b"NSMenuItem\0");
        let sel_init_item = sel(b"initWithTitle:action:keyEquivalent:\0");

        // ── Whether the keys work, and what to do if not ────────────────
        let new_item = |title: &str, action: *mut c_void| -> *mut c_void {
            let f: extern "C" fn(
                *mut c_void,
                *mut c_void,
                *mut c_void,
                *mut c_void,
                *mut c_void,
            ) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
            let item = msg0(menuitem_cls, sel(b"alloc\0"));
            f(item, sel_init_item, nsstring(title), action, nsstring(""))
        };
        // Without an action it is grey. `show_hook_state` writes the title.
        let status_item = new_item("", std::ptr::null_mut());
        HOOK_STATUS_ITEM.store(status_item, Ordering::Release);
        msg1_ptr(menu, sel(b"addItem:\0"), status_item);
        let help_item = new_item("Troubleshooting\u{2026}", sel(b"troubleshoot:\0"));
        let help_target = crate::prefs::get_action_target();
        if !help_target.is_null() {
            msg1_ptr(help_item, sel(b"setTarget:\0"), help_target);
        }
        msg1_ptr(menu, sel(b"addItem:\0"), help_item);

        // ── What programs may do, and how to stop it ────────────────────
        let clx_do_item = new_item("", std::ptr::null_mut());
        if !help_target.is_null() {
            msg1_ptr(clx_do_item, sel(b"setTarget:\0"), help_target);
        }
        CLX_DO_ITEM.store(clx_do_item, Ordering::Release);
        refresh_clx_do_item();
        msg1_ptr(menu, sel(b"addItem:\0"), clx_do_item);
        let connect_item = new_item("Connect an Agent\u{2026}", sel(b"connectAgent:\0"));
        if !help_target.is_null() {
            msg1_ptr(connect_item, sel(b"setTarget:\0"), help_target);
        }
        msg1_ptr(menu, sel(b"addItem:\0"), connect_item);

        // ── "Preferences…" menu item ────────────────────────────────────
        let prefs_alloc = msg0(menuitem_cls, sel(b"alloc\0"));
        let prefs_title = nsstring("Preferences\u{2026}");
        let prefs_action = sel(b"openPrefs:\0");
        let prefs_key = nsstring(",");
        let prefs_item: *mut c_void = {
            let f: extern "C" fn(
                *mut c_void,
                *mut c_void,
                *mut c_void,
                *mut c_void,
                *mut c_void,
            ) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
            f(
                prefs_alloc,
                sel_init_item,
                prefs_title,
                prefs_action,
                prefs_key,
            )
        };

        // Set the target to our CLXPrefsActionTarget instance.
        let action_target = crate::prefs::get_action_target();
        if !action_target.is_null() {
            msg1_ptr(prefs_item, sel(b"setTarget:\0"), action_target);
        }

        // [menu addItem:prefsItem];
        msg1_ptr(menu, sel(b"addItem:\0"), prefs_item);

        // ── "Restart" menu item ─────────────────────────────────────────
        let restart_alloc = msg0(menuitem_cls, sel(b"alloc\0"));
        let restart_title = nsstring("Restart");
        let restart_action = sel(b"restartApp:\0");
        let restart_key = nsstring("r");
        let restart_item: *mut c_void = {
            let f: extern "C" fn(
                *mut c_void,
                *mut c_void,
                *mut c_void,
                *mut c_void,
                *mut c_void,
            ) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
            f(
                restart_alloc,
                sel_init_item,
                restart_title,
                restart_action,
                restart_key,
            )
        };
        if !action_target.is_null() {
            msg1_ptr(restart_item, sel(b"setTarget:\0"), action_target);
        }
        msg1_ptr(menu, sel(b"addItem:\0"), restart_item);

        // ── "Launch at Login" checkbox menu item ────────────────────────
        let login_alloc = msg0(menuitem_cls, sel(b"alloc\0"));
        let login_title = nsstring("Launch at Login");
        let login_action = sel(b"toggleLaunchAtLogin:\0");
        let login_key = nsstring("");
        let login_item: *mut c_void = {
            let f: extern "C" fn(
                *mut c_void,
                *mut c_void,
                *mut c_void,
                *mut c_void,
                *mut c_void,
            ) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
            f(
                login_alloc,
                sel_init_item,
                login_title,
                login_action,
                login_key,
            )
        };
        if !action_target.is_null() {
            msg1_ptr(login_item, sel(b"setTarget:\0"), action_target);
        }
        msg0(login_item, sel(b"retain\0"));
        LOGIN_ITEM.store(login_item, Ordering::Release);
        msg1_ptr(menu, sel(b"addItem:\0"), login_item);

        // ── "Voice Recordings…" menu item ───────────────────────────────
        let voice_alloc = msg0(menuitem_cls, sel(b"alloc\0"));
        let voice_title = nsstring("Voice Recordings\u{2026}");
        let voice_action = sel(b"openVoiceFolder:\0");
        let voice_key = nsstring("");
        let voice_item: *mut c_void = {
            let f: extern "C" fn(
                *mut c_void,
                *mut c_void,
                *mut c_void,
                *mut c_void,
                *mut c_void,
            ) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
            f(
                voice_alloc,
                sel_init_item,
                voice_title,
                voice_action,
                voice_key,
            )
        };
        if !action_target.is_null() {
            msg1_ptr(voice_item, sel(b"setTarget:\0"), action_target);
        }
        msg1_ptr(menu, sel(b"addItem:\0"), voice_item);

        // ── "Mic: Standard…" menu item (label updated dynamically) ─────
        let mic_alloc = msg0(menuitem_cls, sel(b"alloc\0"));
        let mic_title = nsstring("Mic\u{2026}"); // placeholder; refreshed on menuWillOpen:
        let mic_action = sel(b"showMicPicker:\0");
        let mic_key = nsstring("");
        let mic_item: *mut c_void = {
            let f: extern "C" fn(
                *mut c_void,
                *mut c_void,
                *mut c_void,
                *mut c_void,
                *mut c_void,
            ) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
            f(mic_alloc, sel_init_item, mic_title, mic_action, mic_key)
        };
        if !action_target.is_null() {
            msg1_ptr(mic_item, sel(b"setTarget:\0"), action_target);
        }
        msg0(mic_item, sel(b"retain\0"));
        MIC_ITEM.store(mic_item, Ordering::Release);
        msg1_ptr(menu, sel(b"addItem:\0"), mic_item);

        // Set delegate so menuWillOpen: fires before the menu is shown.
        let delegate = create_menu_delegate();
        if !delegate.is_null() {
            msg0(delegate, sel(b"retain\0"));
            msg1_ptr(menu, sel(b"setDelegate:\0"), delegate);
        }
        // Populate label/checkbox immediately so first open isn't blank/stale.
        refresh_mic_item();
        refresh_login_item();

        // ── Separator ───────────────────────────────────────────────────
        let separator = msg0(menuitem_cls, sel(b"separatorItem\0"));
        msg1_ptr(menu, sel(b"addItem:\0"), separator);

        // ── "Quit CapsLockX" menu item ──────────────────────────────────
        let quit_alloc = msg0(menuitem_cls, sel(b"alloc\0"));
        let title = nsstring("Quit CapsLockX");
        let action = sel(b"terminate:\0");
        let key_equiv = nsstring("q");
        let quit_item: *mut c_void = {
            let f: extern "C" fn(
                *mut c_void,
                *mut c_void,
                *mut c_void,
                *mut c_void,
                *mut c_void,
            ) -> *mut c_void = std::mem::transmute(objc_msgSend as *const ());
            f(quit_alloc, sel_init_item, title, action, key_equiv)
        };

        // Set the target to NSApplication.sharedApplication so terminate: is sent there.
        let nsapp_cls = cls(b"NSApplication\0");
        let shared_app = msg0(nsapp_cls, sel(b"sharedApplication\0"));
        if !shared_app.is_null() {
            msg1_ptr(quit_item, sel(b"setTarget:\0"), shared_app);
        }

        // [menu addItem:quitItem];
        msg1_ptr(menu, sel(b"addItem:\0"), quit_item);

        // [item setMenu:menu];
        msg1_ptr(item, sel(b"setMenu:\0"), menu);

        eprintln!("[CLX] tray: status bar icon installed");
    }
}

/// Update the tray icon to reflect whether CapsLockX is active. From any thread.
pub fn update_tray_icon(active: bool) {
    ACTIVE.store(active, Ordering::Release);
    if !STATUS_ITEM.load(Ordering::Acquire).is_null() {
        crate::permission::on_main(|_| show_icon());
    }
}

// ── What programs may do ─────────────────────────────────────────────────────

pub fn clx_do() -> Allowed {
    *CLX_DO.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether that is something new.
fn keep_clx_do(allowed: Allowed) -> bool {
    let mut kept = CLX_DO.lock().unwrap_or_else(|e| e.into_inner());
    std::mem::replace(&mut *kept, allowed) != allowed
}

/// Show what programs may do through `clx-do`: with a dot on the icon, and with words in the
/// menu. From any thread, and cheap while it stays the same.
pub fn show_clx_do(allowed: Allowed) {
    if keep_clx_do(allowed) {
        crate::permission::on_main(|_| {
            show_icon();
            refresh_clx_do_item();
            show_hook_state();
            crate::prefs::show_clx_do(clx_do());
        });
    }
}

/// The words for it in the menu, and whether one can choose them.
fn about_clx_do(allowed: Allowed) -> (String, bool) {
    match allowed.any() {
        true => (format!("Turn Off clx-do ({})", allowed.in_words()), true),
        false => ("clx-do is off".into(), false),
    }
}

/// Main thread.
fn refresh_clx_do_item() {
    let item = CLX_DO_ITEM.load(Ordering::Acquire);
    if item.is_null() {
        return;
    }
    let (title, works) = about_clx_do(clx_do());
    unsafe {
        msg1_ptr(item, sel(b"setTitle:\0"), nsstring(&title));
        // Without an action it is grey.
        let action = match works {
            true => sel(b"turnOffClxDo:\0"),
            false => std::ptr::null_mut(),
        };
        msg1_ptr(item, sel(b"setAction:\0"), action);
    }
}

// ── PTT (push-to-talk) state indicator ────────────────────────────────────
// Reuses the NSStatusItem's `title` alongside the image so we don't fight
// the existing active/inactive icon switching. Single glyph per state.

static PTT_STATE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Set the PTT tray glyph. 0=Idle, 1=Recording, 2=Processing, 3=NoteMode.
pub fn set_ptt_tray_glyph(state: u8) {
    use std::sync::atomic::Ordering;
    if PTT_STATE.swap(state, Ordering::AcqRel) == state {
        return; // no change — skip dispatch
    }
    unsafe {
        extern "C" {
            fn dispatch_async_f(
                queue: *mut c_void,
                context: *mut c_void,
                work: extern "C" fn(*mut c_void),
            );
            fn dlsym(handle: *mut c_void, symbol: *const std::ffi::c_char) -> *mut c_void;
        }
        const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;

        extern "C" fn apply(_ctx: *mut c_void) {
            unsafe {
                let item = STATUS_ITEM.load(Ordering::Acquire);
                if item.is_null() {
                    return;
                }
                let button = msg0(item, sel(b"button\0"));
                if button.is_null() {
                    return;
                }
                let glyph = match PTT_STATE.load(Ordering::Acquire) {
                    1 => "🎤",
                    2 => "⋯",
                    3 => "📝",
                    _ => "",
                };
                msg1_ptr(button, sel(b"setTitle:\0"), nsstring(glyph));
            }
        }
        let sym = dlsym(RTLD_DEFAULT, b"_dispatch_main_q\0".as_ptr() as *const _);
        if sym.is_null() {
            return;
        }
        dispatch_async_f(sym, std::ptr::null_mut(), apply);
    }
}

// ── Whether the keys work ────────────────────────────────────────────────────

/// The first line of the menu, and the help for it.
fn about(hook: Hook) -> (&'static str, &'static str) {
    match hook {
        Hook::Ready => (
            "Hotkeys ready",
            "macOS sends the keys to CapsLockX. If they still do not work, choose Restart in \
             the menu.",
        ),
        Hook::NoPermission => (
            "Hotkeys unavailable: Accessibility permission needed",
            "macOS does not let CapsLockX control this Mac. The button opens System Settings. As \
             soon as it is allowed there, the keys work, without a restart.",
        ),
        Hook::Refused => (
            "Hotkeys unavailable: macOS refuses the keyboard hook",
            "Close this window, and CapsLockX tries again every second. If that does not help, \
             choose Restart in the menu.",
        ),
    }
}

/// Write in the menu, and for the pointer on the icon, whether the keys work. Main thread.
pub fn show_hook_state() {
    let (status, _) = about(crate::hook::state());
    let allowed = clx_do();
    let tip = match allowed.any() {
        true => format!("{status}. clx-do may {}", allowed.in_words()),
        false => status.to_string(),
    };
    unsafe {
        let item = HOOK_STATUS_ITEM.load(Ordering::Acquire);
        if !item.is_null() {
            msg1_ptr(item, sel(b"setTitle:\0"), nsstring(status));
        }
        let icon = STATUS_ITEM.load(Ordering::Acquire);
        if !icon.is_null() {
            let button = msg0(icon, sel(b"button\0"));
            msg1_ptr(button, sel(b"setToolTip:\0"), nsstring(&tip));
        }
    }
}

/// The window behind "Troubleshooting…". Main thread.
pub fn troubleshoot() {
    const FIRST_BUTTON: isize = 1000; // NSAlertFirstButtonReturn
    let hook = crate::hook::state();
    let (status, help) = about(hook);
    // Never while the hook works: if the user then turns clx off in that list, the whole
    // keyboard can stop.
    let asks = hook == Hook::NoPermission;
    let mut help = help.to_string();
    if let Some(other) = crate::permission::launched_by().filter(|_| asks) {
        help += &format!(" \"{other}\" has started CapsLockX, so that is the app to allow.");
    }
    let buttons = ["Open System Settings", "Close"];
    let answer = show_alert(status, &help, &buttons[usize::from(!asks)..]);
    if asks && answer == FIRST_BUTTON {
        crate::permission::ask_accessibility();
    }
}

/// Tell the user something that must not be missed. Main thread.
pub fn tell(what: &str, more: &str) {
    show_alert(what, more, &["Close"]);
}

/// Returns the button that was chosen. Main thread.
fn show_alert(what: &str, more: &str, buttons: &[&str]) -> isize {
    unsafe {
        let alert = msg0(msg0(cls(b"NSAlert\0"), sel(b"alloc\0")), sel(b"init\0"));
        msg1_ptr(alert, sel(b"setMessageText:\0"), nsstring(what));
        msg1_ptr(alert, sel(b"setInformativeText:\0"), nsstring(more));
        for button in buttons {
            msg1_ptr(alert, sel(b"addButtonWithTitle:\0"), nsstring(button));
        }
        // An app without a window opens the alert behind the others.
        let app = msg0(cls(b"NSApplication\0"), sel(b"sharedApplication\0"));
        let activate: extern "C" fn(*mut c_void, *mut c_void, i64) =
            std::mem::transmute(objc_msgSend as *const ());
        activate(app, sel(b"activateIgnoringOtherApps:\0"), 1);
        let run: extern "C" fn(*mut c_void, *mut c_void) -> isize =
            std::mem::transmute(objc_msgSend as *const ());
        let answer = run(alert, sel(b"runModal\0"));
        msg0(alert, sel(b"release\0"));
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_says_what_programs_may_do() {
        let act = Allowed {
            act: true,
            ..Allowed::NOTHING
        };
        let (title, works) = about_clx_do(act);
        assert_eq!(title, "Turn Off clx-do (type and click)");
        assert!(works);
        assert!(!about_clx_do(Allowed::NOTHING).1);
    }

    /// Turning clx off in that list while the hook works can stop the whole keyboard.
    #[test]
    fn only_a_missing_permission_sends_the_user_to_the_settings() {
        let sends = |hook| about(hook).1.contains("System Settings");
        assert!(sends(Hook::NoPermission));
        assert!(!sends(Hook::Refused) && !sends(Hook::Ready));
    }
}
