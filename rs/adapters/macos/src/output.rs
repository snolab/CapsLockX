//! MacPlatform – implements the `Platform` trait using Core Graphics.
//!
//! Uses `CGEventPost` to inject keyboard and mouse events.
//! Tags injected events with a user-data field so the hook can skip them.

use core_graphics::display::CGDisplay;
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTapLocation, CGEventType, CGMouseButton, EventField,
    ScrollEventUnit,
};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::geometry::CGPoint;

use capslockx_core::access::Access;
use capslockx_core::hit::Hit;
use capslockx_core::platform::{no_key_gives, Area, ArrangeMode, Front, MouseButton, Scene};
use capslockx_core::{KeyCode, Platform};

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use crate::key_map::keycode_to_cg_keycode;
use crate::layout::{self, Stroke};

// ── Window cycle state ──────────────────────────────────────────────────────
// Snapshot the pid list on first press, then walk through it on subsequent
// presses.  Resets after 1 second of inactivity so a fresh press gets a
// fresh snapshot.

/// Cached window order settings — updated by prefs hot-reload,
/// read by the AccModel ticker thread without touching the filesystem.
static CYCLE_ORDER: Mutex<Option<String>> = Mutex::new(None);
static ARRANGE_ORDER: Mutex<Option<String>> = Mutex::new(None);

// ── Background window-list cache ─────────────────────────────────────────────
// list_all_windows() takes ~1.5s because macOS serializes per-app AX IPC.
// We pre-warm by refreshing every 500ms in a background thread so that
// Space+Z / Space+C reads from cache and feels instant.

struct WindowListCache {
    windows: Vec<WindowEntry>,
    at: Instant,
}
static WINDOW_LIST_CACHE: Mutex<Option<WindowListCache>> = Mutex::new(None);
static WINDOW_LIST_REFRESHING: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
/// How often clx has changed the desktop. A list that was begun before is of the old one.
static DESKTOP_SWITCHES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Start an async refresh of the window-list cache (no-op if one is already running).
fn refresh_window_cache_async() {
    use std::sync::atomic::Ordering;
    if WINDOW_LIST_REFRESHING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        let switches = DESKTOP_SWITCHES.load(Ordering::SeqCst);
        let windows = list_all_windows();
        let mut cache = WINDOW_LIST_CACHE.lock().unwrap();
        if switches == DESKTOP_SWITCHES.load(Ordering::SeqCst) {
            *cache = Some(WindowListCache {
                windows,
                at: Instant::now(),
            });
        }
        drop(cache);
        WINDOW_LIST_REFRESHING.store(false, std::sync::atomic::Ordering::SeqCst);
    });
}

/// Start the background polling loop that keeps the cache warm.
/// Call once at startup from MacPlatform::new().
pub fn start_window_cache_warmer() {
    // Kick off the first refresh immediately.
    refresh_window_cache_async();
    std::thread::spawn(|| loop {
        std::thread::sleep(std::time::Duration::from_millis(500));
        refresh_window_cache_async();
    });
}

/// Stale-while-revalidate: return from the cache at once, kick a background refresh.
/// Waits only while there is no list: on the first call, and right after a number key.
fn list_all_windows_cached() -> Vec<WindowEntry> {
    // Always trigger a background refresh (no-op if one is already running).
    refresh_window_cache_async();

    let cached = {
        let guard = WINDOW_LIST_CACHE.lock().unwrap();
        guard.as_ref().map(|c| c.windows.clone())
    };

    if let Some(windows) = cached {
        // Return immediately — may be slightly stale, background refresh is running.
        windows
    } else {
        let windows = list_all_windows();
        *WINDOW_LIST_CACHE.lock().unwrap() = Some(WindowListCache {
            windows: windows.clone(),
            at: Instant::now(),
        });
        windows
    }
}

/// The windows of this desktop, from the cache unless that is still of the desktop that was
/// here half a second ago.
fn list_windows_here() -> Vec<WindowEntry> {
    let windows = list_all_windows_cached();
    let on_screen = build_window_bounds_map();
    let is_gone = |w: &WindowEntry| !on_screen.contains_key(&w.window_id);
    if windows.is_empty() || windows.iter().any(is_gone) {
        return list_all_windows();
    }
    windows
}

fn get_cycle_order() -> String {
    CYCLE_ORDER
        .lock()
        .unwrap()
        .clone()
        .unwrap_or_else(|| "y,x".to_string())
}

pub fn set_cycle_order(order: &str) {
    *CYCLE_ORDER.lock().unwrap() = Some(order.to_string());
}

fn get_arrange_order() -> String {
    ARRANGE_ORDER
        .lock()
        .unwrap()
        .clone()
        .unwrap_or_else(|| "y,x".to_string())
}

pub fn set_arrange_order(order: &str) {
    *ARRANGE_ORDER.lock().unwrap() = Some(order.to_string());
}

struct CycleState {
    windows: Vec<WindowEntry>,
    index: usize,
    last_use: Instant,
    last_activated_wid: u32, // the window_id we last activated
}

static CYCLE: Mutex<Option<CycleState>> = Mutex::new(None);

// Raw FFI bindings not exposed by the core-graphics crate.
extern "C" {
    fn CGEventSourceButtonState(
        source_state_id: core_graphics::event_source::CGEventSourceStateID,
        button: u32,
    ) -> bool;
    fn CGEventSourceKeyState(
        source_state_id: core_graphics::event_source::CGEventSourceStateID,
        key: core_graphics::event::CGKeyCode,
    ) -> bool;
}

// ── Window-cycling FFI ──────────────────────────────────────────────────────

use core_foundation::base::{CFRelease, TCFType};
use core_foundation::string::CFString;

type CFArrayRef = *const std::ffi::c_void;

extern "C" {
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> CFArrayRef;
}

// Objective-C runtime FFI for NSRunningApplication.
extern "C" {
    fn objc_getClass(name: *const std::ffi::c_char) -> *mut std::ffi::c_void;
    fn sel_registerName(name: *const std::ffi::c_char) -> *mut std::ffi::c_void;
    fn objc_msgSend(
        receiver: *mut std::ffi::c_void,
        sel: *mut std::ffi::c_void,
        ...
    ) -> *mut std::ffi::c_void;
}

// ── Accessibility API FFI for per-window cycling ────────────────────────────

type AXUIElementRef = *mut std::ffi::c_void;
type CFStringRefRaw = *const std::ffi::c_void;

extern "C" {
    fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
    fn AXUIElementCopyAttributeValue(
        element: AXUIElementRef,
        attribute: CFStringRefRaw,
        value: *mut *mut std::ffi::c_void,
    ) -> i32;
    fn AXUIElementPerformAction(element: AXUIElementRef, action: CFStringRefRaw) -> i32;
    fn AXUIElementSetAttributeValue(
        element: AXUIElementRef,
        attribute: CFStringRefRaw,
        value: *const std::ffi::c_void,
    ) -> i32;
    fn AXValueCreate(value_type: i32, value: *const std::ffi::c_void) -> *mut std::ffi::c_void;
}

/// A single window: app pid + CGWindowID for stable tracking.
#[derive(Clone, Default)]
struct WindowEntry {
    pid: i64,
    window_id: u32, // CGWindowID — stable across z-order changes
    window_index: usize,
    title: String,
    display_id: u32, // CGDirectDisplayID of the screen this window is on
    cx: f64,         // center X in global screen coordinates
    cy: f64,         // center Y
    arranges: bool,  // Space+C moves it, see `arranges`
}

/// Bubbles and find bars are no windows for Space+Z and Space+C. Chrome reports them
/// ("Restore pages?") as `AXUnknown` of a fixed size. Frameless windows of other apps can
/// be `AXUnknown` too, but those can be resized.
fn is_bubble(subrole: &str, resizable: bool) -> bool {
    subrole == "AXUnknown" && !resizable
}

/// Whether Space+C gives a window of this kind its own place. Panels and dialogs belong
/// to another window, so they stay where they are.
fn arranges(subrole: &str) -> bool {
    !matches!(
        subrole,
        "AXDialog" | "AXSystemDialog" | "AXFloatingWindow" | "AXSystemFloatingWindow"
    )
}

/// Where Space+Z is now: at the window in front if the user went there, else at `index`.
/// A dialog comes to the front together with its window, and that is not the user.
fn cycle_position(windows: &[WindowEntry], index: usize, front: u32) -> usize {
    let index = index.min(windows.len() - 1);
    let in_front = windows.iter().position(|w| w.window_id == front);
    in_front
        .filter(|at| windows[*at].arranges || windows[*at].pid != windows[index].pid)
        .unwrap_or(index)
}

/// Bucket size for position-based window ordering (pixels).
/// Windows within this many pixels of each other on the bucket axis
/// are considered to be on the same "row" or "column".
const POSITION_BUCKET_PX: f64 = 150.0;

/// Sort windows by the configured cycle order.
fn sort_windows_by_order(windows: &mut Vec<WindowEntry>, order: &str) {
    match order {
        "column" => {
            // x-bucket, then y — column-major (default)
            windows.sort_by(|a, b| {
                let ax = (a.cx / POSITION_BUCKET_PX) as i64;
                let bx = (b.cx / POSITION_BUCKET_PX) as i64;
                ax.cmp(&bx)
                    .then_with(|| a.cy.partial_cmp(&b.cy).unwrap_or(std::cmp::Ordering::Equal))
            });
        }
        "row" => {
            // y-bucket, then x — row-major (reading order)
            windows.sort_by(|a, b| {
                let ay = (a.cy / POSITION_BUCKET_PX) as i64;
                let by = (b.cy / POSITION_BUCKET_PX) as i64;
                ay.cmp(&by)
                    .then_with(|| a.cx.partial_cmp(&b.cx).unwrap_or(std::cmp::Ordering::Equal))
            });
        }
        "diagonal" => {
            // x+y, then x — diagonal sweep
            windows.sort_by(|a, b| {
                let da = ((a.cx + a.cy) * 100.0) as i64;
                let db = ((b.cx + b.cy) * 100.0) as i64;
                da.cmp(&db).then_with(|| {
                    let xa = (a.cx * 100.0) as i64;
                    let xb = (b.cx * 100.0) as i64;
                    xa.cmp(&xb)
                })
            });
        }
        "linear" => {
            // x + 2*y — weighted linear combination
            windows.sort_by(|a, b| {
                let va = ((a.cx + 2.0 * a.cy) * 100.0) as i64;
                let vb = ((b.cx + 2.0 * b.cy) * 100.0) as i64;
                va.cmp(&vb)
            });
        }
        "x,y" => {
            // Pure x then y — no bucketing
            windows.sort_by(|a, b| {
                a.cx.partial_cmp(&b.cx)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.cy.partial_cmp(&b.cy).unwrap_or(std::cmp::Ordering::Equal))
            });
        }
        "y,x" => {
            // Pure y then x — no bucketing
            windows.sort_by(|a, b| {
                a.cy.partial_cmp(&b.cy)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.cx.partial_cmp(&b.cx).unwrap_or(std::cmp::Ordering::Equal))
            });
        }
        _ => {
            // "id" — legacy: display, pid, window_id
            windows.sort_by_key(|w| (w.display_id, w.pid, w.window_id));
        }
    }
}

/// The order of Space+Z: display by display, from left to right, and on each display in
/// the configured order.
fn sort_for_cycle(windows: &mut Vec<WindowEntry>, order: &str, displays: &[u32]) {
    sort_windows_by_order(windows, order);
    windows.sort_by_key(|w| displays.iter().position(|id| *id == w.display_id));
}

/// The displays from left to right, then from top to bottom.
fn displays_in_order() -> Vec<u32> {
    let mut displays = CGDisplay::active_displays().unwrap_or_default();
    displays.sort_by_key(|id| {
        let origin = CGDisplay::new(*id).bounds().origin;
        (origin.x as i64, origin.y as i64)
    });
    displays
}

/// Where Space+Z goes from `index`, None past either end.
fn next_in_cycle(index: usize, dir: i32, len: usize) -> Option<usize> {
    let next = if dir > 0 {
        index.checked_add(1)
    } else {
        index.checked_sub(1)
    };
    next.filter(|next| *next < len)
}

/// The first window for `dir` 1, the last one for -1.
fn edge_of_cycle(dir: i32, len: usize) -> usize {
    if dir > 0 {
        0
    } else {
        len - 1
    }
}

/// After a switch of the desktop: focus its first (`dir` 1) or last window, and let
/// Space+Z go on from there. False if no window appears.
pub(crate) fn focus_edge_window(dir: i32) -> bool {
    let begin = Instant::now();
    while begin.elapsed().as_millis() < 700 {
        let mut windows = list_all_windows();
        if windows.is_empty() {
            std::thread::sleep(std::time::Duration::from_millis(50));
            continue;
        }
        *WINDOW_LIST_CACHE.lock().unwrap() = Some(WindowListCache {
            windows: windows.clone(),
            at: Instant::now(),
        });
        sort_for_cycle(&mut windows, &get_cycle_order(), &displays_in_order());
        let index = edge_of_cycle(dir, windows.len());
        let entry = windows[index].clone();
        *CYCLE.lock().unwrap() = Some(CycleState {
            windows,
            index,
            last_use: Instant::now(),
            last_activated_wid: entry.window_id,
        });
        activate_window(&entry);
        return true;
    }
    false
}

/// The desktop has changed: let Space+Z start again from the window in front. The old lists
/// would lead back.
pub(crate) fn restart_cycle() {
    DESKTOP_SWITCHES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    *WINDOW_LIST_CACHE.lock().unwrap() = None;
    *CYCLE.lock().unwrap() = None;
}

struct Press {
    button: u32,
    at: CGPoint,
    when: Instant,
    nth: i64,
}

static LAST_PRESS: Mutex<Option<Press>> = Mutex::new(None);

/// The how manyth click in a row at one place this is. Without it no program takes two clicks
/// for a double click.
fn clicks(button: u32, pressed: bool, at: CGPoint) -> i64 {
    /// So many points a hand can move between them.
    const NEAR: f64 = 5.0;
    let mut last = LAST_PRESS.lock().unwrap_or_else(|e| e.into_inner());
    let same = last.as_ref().filter(|it| it.button == button);
    if !pressed {
        return same.map_or(1, |it| it.nth);
    }
    let in_a_row = same.filter(|it| {
        it.when.elapsed().as_secs_f64() < objc2_app_kit::NSEvent::doubleClickInterval()
            && (it.at.x - at.x).abs() < NEAR
            && (it.at.y - at.y).abs() < NEAR
    });
    let nth = in_a_row.map_or(1, |it| it.nth + 1);
    *last = Some(Press {
        button,
        at,
        when: Instant::now(),
        nth,
    });
    nth
}

/// Focus this window of a program.
pub(crate) fn focus_window(pid: i32, window_id: u32) {
    activate_window(&WindowEntry {
        pid: pid.into(),
        window_id,
        window_index: usize::MAX, // no other one if it is gone
        ..WindowEntry::default()
    });
}

/// Whether a program has a window on any desktop or in the Dock, or its menu open.
fn has_window(pid: i32) -> bool {
    use core_foundation::array::CFArray;
    use core_foundation::base::CFType;
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::number::CFNumber;
    use core_graphics::window::{
        copy_window_info, kCGNullWindowID, kCGWindowIsOnscreen, kCGWindowLayer,
        kCGWindowListOptionAll, kCGWindowNumber, kCGWindowOwnerPID,
    };
    /// Up to macOS 15 the icon in the menu bar is a window of its program.
    const MENU_BAR_ICON: i32 = 25;
    let Some(windows) = copy_window_info(kCGWindowListOptionAll, kCGNullWindowID) else {
        // Nobody can tell, so do not count on it that there is none.
        return true;
    };
    let on_desktops = crate::spaces::windows();
    let is_shown = windows.iter().any(|window| {
        let window: CFDictionary<CFString, CFType> =
            unsafe { CFDictionary::wrap_under_get_rule(*window as _) };
        let number = |key| window.find(key)?.downcast::<CFNumber>()?.to_i32();
        let (owner, layer, id, is_on_screen) = unsafe {
            (
                number(kCGWindowOwnerPID),
                number(kCGWindowLayer),
                number(kCGWindowNumber),
                window.find(kCGWindowIsOnscreen).is_some(),
            )
        };
        // The full list also has the hidden helpers of the program.
        let shows = || is_on_screen || id.is_some_and(|id| on_desktops.contains(&(id as u32)));
        owner == Some(pid) && layer != Some(MENU_BAR_ICON) && shows()
    });
    // In that list a minimized window looks like a closed one. Accessibility knows only the
    // minimized one.
    let listed = || {
        let app = crate::ax::app(pid).filter(|_| crate::permission::may_control())?;
        crate::ax::attribute(&app, "AXWindows")?.downcast::<CFArray>()
    };
    is_shown || listed().is_some_and(|windows| !windows.is_empty())
}

/// Get the CGWindowID of the frontmost (topmost layer-0) window.
/// Returns 0 if unable to determine.
fn frontmost_window_id() -> u32 {
    frontmost_window_number("kCGWindowNumber") as u32
}

/// The process that owns the frontmost window.
pub(crate) fn frontmost_window_pid() -> Option<i32> {
    match frontmost_window_number("kCGWindowOwnerPID") {
        0 => None,
        pid => Some(pid as i32),
    }
}

/// A numeric property of the frontmost window, 0 if unable to determine.
fn frontmost_window_number(key: &str) -> i64 {
    unsafe {
        extern "C" {
            fn CFArrayGetCount(arr: CFArrayRef) -> isize;
            fn CFArrayGetValueAtIndex(arr: CFArrayRef, idx: isize) -> *const std::ffi::c_void;
            fn CFDictionaryGetValue(
                dict: *const std::ffi::c_void,
                key: *const std::ffi::c_void,
            ) -> *const std::ffi::c_void;
            fn CFNumberGetValue(
                number: *const std::ffi::c_void,
                the_type: i32,
                value_ptr: *mut std::ffi::c_void,
            ) -> bool;
        }

        let on_screen_opts: u32 = (1 << 0) | (1 << 4); // kCGWindowListOptionOnScreenOnly | ExcludeDesktopElements
        let list_ref = CGWindowListCopyWindowInfo(on_screen_opts, 0);
        if list_ref.is_null() {
            return 0;
        }

        let count = CFArrayGetCount(list_ref);
        let key_layer = CFString::new("kCGWindowLayer");
        let key_wid = CFString::new(key);

        let mut result: i64 = 0;
        for i in 0..count {
            let dict = CFArrayGetValueAtIndex(list_ref, i);
            if dict.is_null() {
                continue;
            }
            let layer_ref = CFDictionaryGetValue(dict, key_layer.as_concrete_TypeRef() as *const _);
            if layer_ref.is_null() {
                continue;
            }
            let mut layer: i64 = 0;
            CFNumberGetValue(layer_ref, 4, &mut layer as *mut _ as *mut _);
            if layer == 0 {
                let wid_ref = CFDictionaryGetValue(dict, key_wid.as_concrete_TypeRef() as *const _);
                if !wid_ref.is_null() {
                    let mut wid: i64 = 0;
                    CFNumberGetValue(wid_ref, 4, &mut wid as *mut _ as *mut _);
                    result = wid;
                }
                break; // First layer-0 window = frontmost
            }
        }
        CFRelease(list_ref);
        result
    }
}

/// Get the AXWindows array for an app, return (element_ref, array_ref, count).
/// Caller must CFRelease both refs when done.
unsafe fn ax_windows_for_pid(pid: i32) -> Option<(AXUIElementRef, *mut std::ffi::c_void, usize)> {
    let app_ref = AXUIElementCreateApplication(pid);
    if app_ref.is_null() {
        return None;
    }

    let attr = CFString::new("AXWindows");
    let mut value: *mut std::ffi::c_void = std::ptr::null_mut();
    let err = AXUIElementCopyAttributeValue(
        app_ref,
        attr.as_concrete_TypeRef() as CFStringRefRaw,
        &mut value,
    );
    if err != 0 || value.is_null() {
        CFRelease(app_ref as *const _);
        return None;
    }

    extern "C" {
        fn CFArrayGetCount(arr: CFArrayRef) -> isize;
    }
    let count = CFArrayGetCount(value as CFArrayRef) as usize;
    Some((app_ref, value, count))
}

/// Get the title of an AX window element.
unsafe fn ax_window_title(win: *mut std::ffi::c_void) -> String {
    ax_string_attr(win, "AXTitle")
}

/// Read a text AX attribute. Empty on any error or when it is absent.
unsafe fn ax_string_attr(win: *mut std::ffi::c_void, attr: &str) -> String {
    let attr = CFString::new(attr);
    let mut value: *mut std::ffi::c_void = std::ptr::null_mut();
    let err = AXUIElementCopyAttributeValue(
        win,
        attr.as_concrete_TypeRef() as CFStringRefRaw,
        &mut value,
    );
    if err != 0 || value.is_null() {
        return String::new();
    }

    let sel_utf8 = sel_registerName(b"UTF8String\0".as_ptr() as *const _);
    let cstr: *const std::ffi::c_char = {
        let f: extern "C" fn(
            *mut std::ffi::c_void,
            *mut std::ffi::c_void,
        ) -> *const std::ffi::c_char = std::mem::transmute(objc_msgSend as *const ());
        f(value, sel_utf8)
    };
    let text = if !cstr.is_null() {
        std::ffi::CStr::from_ptr(cstr)
            .to_string_lossy()
            .into_owned()
    } else {
        String::new()
    };
    CFRelease(value as *const _);
    text
}

/// Whether the size of an AX window can be changed.
unsafe fn ax_resizable(win: *mut std::ffi::c_void) -> bool {
    extern "C" {
        fn AXUIElementIsAttributeSettable(
            element: AXUIElementRef,
            attribute: CFStringRefRaw,
            settable: *mut u8,
        ) -> i32;
    }
    let attr = CFString::new("AXSize");
    let mut settable = 0;
    let name = attr.as_concrete_TypeRef() as CFStringRefRaw;
    AXUIElementIsAttributeSettable(win as AXUIElementRef, name, &mut settable) == 0 && settable != 0
}

/// Determine which display contains the given point (center of a window).
/// Returns the CGDirectDisplayID, falling back to the main display.
fn display_for_point(cx: f64, cy: f64) -> u32 {
    let displays = CGDisplay::active_displays().unwrap_or_default();
    for id in &displays {
        let r = CGDisplay::new(*id).bounds();
        if cx >= r.origin.x
            && cx < r.origin.x + r.size.width
            && cy >= r.origin.y
            && cy < r.origin.y + r.size.height
        {
            return *id;
        }
    }
    CGDisplay::main().id
}

/// Build a map from CGWindowID → (center_x, center_y) using CGWindowList bounds.
fn build_window_bounds_map() -> std::collections::HashMap<u32, (f64, f64)> {
    const ON_SCREEN_ONLY: u32 = 1 << 0;
    window_centers(ON_SCREEN_ONLY, 0.0)
}

/// The windows of every desktop. Small ones are left out: apps keep hidden helpers there.
pub(crate) fn window_ids_on_all_desktops() -> std::collections::HashSet<u32> {
    window_centers(0, 100.0).into_keys().collect()
}

fn window_centers(option: u32, min_size: f64) -> std::collections::HashMap<u32, (f64, f64)> {
    unsafe {
        extern "C" {
            fn CFArrayGetCount(arr: CFArrayRef) -> isize;
            fn CFArrayGetValueAtIndex(arr: CFArrayRef, idx: isize) -> *const std::ffi::c_void;
            fn CFDictionaryGetValue(
                dict: *const std::ffi::c_void,
                key: *const std::ffi::c_void,
            ) -> *const std::ffi::c_void;
            fn CFNumberGetValue(
                number: *const std::ffi::c_void,
                the_type: i32,
                value_ptr: *mut std::ffi::c_void,
            ) -> bool;
            fn CGRectMakeWithDictionaryRepresentation(
                dict: *const std::ffi::c_void,
                rect: *mut [f64; 4],
            ) -> bool;
        }

        let mut map = std::collections::HashMap::new();
        let opts: u32 = option | (1 << 4); // ExcludeDesktopElements
        let list_ref = CGWindowListCopyWindowInfo(opts, 0);
        if list_ref.is_null() {
            return map;
        }

        let count = CFArrayGetCount(list_ref);
        let key_wid = CFString::new("kCGWindowNumber");
        let key_bounds = CFString::new("kCGWindowBounds");
        let key_layer = CFString::new("kCGWindowLayer");

        for i in 0..count {
            let dict = CFArrayGetValueAtIndex(list_ref, i);
            if dict.is_null() {
                continue;
            }
            let layer_ref = CFDictionaryGetValue(dict, key_layer.as_concrete_TypeRef() as *const _);
            if layer_ref.is_null() {
                continue;
            }
            let mut layer: i64 = 0;
            CFNumberGetValue(layer_ref, 4, &mut layer as *mut _ as *mut _);
            if layer != 0 {
                continue;
            }

            let wid_ref = CFDictionaryGetValue(dict, key_wid.as_concrete_TypeRef() as *const _);
            if wid_ref.is_null() {
                continue;
            }
            let mut wid: i64 = 0;
            CFNumberGetValue(wid_ref, 4, &mut wid as *mut _ as *mut _);

            let bounds_ref =
                CFDictionaryGetValue(dict, key_bounds.as_concrete_TypeRef() as *const _);
            if bounds_ref.is_null() {
                continue;
            }
            let mut rect = [0.0f64; 4]; // x, y, w, h
            if CGRectMakeWithDictionaryRepresentation(bounds_ref, &mut rect)
                && rect[2].min(rect[3]) >= min_size
            {
                let cx = rect[0] + rect[2] / 2.0;
                let cy = rect[1] + rect[3] / 2.0;
                map.insert(wid as u32, (cx, cy));
            }
        }
        CFRelease(list_ref);
        map
    }
}

/// Per-pid AX window collection. Called in parallel from list_all_windows.
/// Each call creates its own AX refs — safe for concurrent invocation across different pids.
unsafe fn collect_windows_for_pid(
    pid: i64,
    onscreen_wids: &std::collections::HashSet<u32>,
    bounds_map: &std::collections::HashMap<u32, (f64, f64)>,
    main_display: u32,
) -> Vec<WindowEntry> {
    extern "C" {
        fn CFArrayGetValueAtIndex(arr: CFArrayRef, idx: isize) -> *const std::ffi::c_void;
        fn _AXUIElementGetWindow(element: AXUIElementRef, wid: *mut u32) -> i32;
    }
    let mut entries = Vec::new();
    if let Some((app_ref, arr, count)) = ax_windows_for_pid(pid as i32) {
        for wi in 0..count {
            let win = CFArrayGetValueAtIndex(arr as CFArrayRef, wi as isize);
            if win.is_null() {
                continue;
            }
            let title = ax_window_title(win as *mut _);
            let mut wid: u32 = 0;
            _AXUIElementGetWindow(win as AXUIElementRef, &mut wid);
            if title.is_empty() {
                continue;
            }
            // Skip minimized windows — they still appear in the AX list
            // (and often in CGWindowList with IsOnscreen=true on the Space
            // where they were minimized) but cycling to them silently
            // un-minimizes something the user can't see.
            if ax_bool_attr(win as *mut _, "AXMinimized") {
                continue;
            }
            let on_current_space = wid != 0 && onscreen_wids.contains(&wid);
            if on_current_space {
                let subrole = ax_string_attr(win as *mut _, "AXSubrole");
                let resizable = ax_resizable(win as *mut _);
                if is_bubble(&subrole, resizable) {
                    continue;
                }
                let (cx, cy) = bounds_map.get(&wid).copied().unwrap_or((0.0, 0.0));
                let display_id = if bounds_map.contains_key(&wid) {
                    display_for_point(cx, cy)
                } else {
                    main_display
                };
                entries.push(WindowEntry {
                    pid,
                    window_id: wid,
                    window_index: wi,
                    title,
                    display_id,
                    cx,
                    cy,
                    arranges: arranges(&subrole),
                });
            }
        }
        CFRelease(arr as *const _);
        CFRelease(app_ref as *const _);
    }
    entries
}

/// Read a boolean AX attribute (e.g. AXMinimized, AXFocused). Returns false
/// on any error or when the attribute is absent — a conservative default
/// that keeps the window in the list rather than silently dropping it.
unsafe fn ax_bool_attr(win: *mut std::ffi::c_void, attr: &str) -> bool {
    extern "C" {
        fn CFBooleanGetValue(boolean: *const std::ffi::c_void) -> bool;
    }
    let name = CFString::new(attr);
    let mut value: *mut std::ffi::c_void = std::ptr::null_mut();
    let rc = AXUIElementCopyAttributeValue(
        win as AXUIElementRef,
        name.as_concrete_TypeRef() as CFStringRefRaw,
        &mut value,
    );
    if rc != 0 || value.is_null() {
        return false;
    }
    let b = CFBooleanGetValue(value as *const _);
    CFRelease(value as *const _);
    b
}

/// List all individual windows of the desktops on the screen, in z-order, app by app.
/// Each window is a separate entry.
fn list_all_windows() -> Vec<WindowEntry> {
    let bounds_map = std::sync::Arc::new(build_window_bounds_map());
    let main_display = CGDisplay::main().id;
    unsafe {
        let mut seen_pids = std::collections::HashSet::new();

        extern "C" {
            fn CFArrayGetCount(arr: CFArrayRef) -> isize;
            fn CFArrayGetValueAtIndex(arr: CFArrayRef, idx: isize) -> *const std::ffi::c_void;
            fn CFDictionaryGetValue(
                dict: *const std::ffi::c_void,
                key: *const std::ffi::c_void,
            ) -> *const std::ffi::c_void;
            fn CFNumberGetValue(
                number: *const std::ffi::c_void,
                the_type: i32,
                value_ptr: *mut std::ffi::c_void,
            ) -> bool;
        }

        // 1. On-screen windows in z-order with CGWindowID
        let on_screen_opts: u32 = (1 << 0) | (1 << 4);
        let list_ref = CGWindowListCopyWindowInfo(on_screen_opts, 0);
        let mut ordered_pids: Vec<i64> = Vec::new();
        // Set of all on-screen window IDs (including those without titles).
        let mut onscreen_wids: std::collections::HashSet<u32> = std::collections::HashSet::new();
        if !list_ref.is_null() {
            let count = CFArrayGetCount(list_ref);
            let key_pid = CFString::new("kCGWindowOwnerPID");
            let key_layer = CFString::new("kCGWindowLayer");
            let key_wid = CFString::new("kCGWindowNumber");
            let key_onscreen = CFString::new("kCGWindowIsOnscreen");
            let mut pid_seen = std::collections::HashSet::new();
            for i in 0..count {
                let dict = CFArrayGetValueAtIndex(list_ref, i);
                if dict.is_null() {
                    continue;
                }
                let pid_ref = CFDictionaryGetValue(dict, key_pid.as_concrete_TypeRef() as *const _);
                let layer_ref =
                    CFDictionaryGetValue(dict, key_layer.as_concrete_TypeRef() as *const _);
                let wid_ref = CFDictionaryGetValue(dict, key_wid.as_concrete_TypeRef() as *const _);
                if pid_ref.is_null() || layer_ref.is_null() {
                    continue;
                }
                let mut pid: i64 = 0;
                let mut layer: i64 = 0;
                let mut wid: i64 = 0;
                CFNumberGetValue(pid_ref, 4, &mut pid as *mut _ as *mut _);
                CFNumberGetValue(layer_ref, 4, &mut layer as *mut _ as *mut _);
                if !wid_ref.is_null() {
                    CFNumberGetValue(wid_ref, 4, &mut wid as *mut _ as *mut _);
                }

                if layer == 0 {
                    // Skip windows not on the current Space (kCGWindowIsOnscreen).
                    extern "C" {
                        fn CFBooleanGetValue(boolean: *const std::ffi::c_void) -> bool;
                    }
                    let onscreen_ref =
                        CFDictionaryGetValue(dict, key_onscreen.as_concrete_TypeRef() as *const _);
                    let is_onscreen = if !onscreen_ref.is_null() {
                        CFBooleanGetValue(onscreen_ref)
                    } else {
                        true // absent = assume on-screen
                    };
                    if !is_onscreen {
                        continue;
                    }

                    // Track all on-screen wids (even without title) for Space filtering.
                    if wid != 0 {
                        onscreen_wids.insert(wid as u32);
                    }

                    if pid_seen.insert(pid) {
                        ordered_pids.push(pid);
                    }
                }
            }
            CFRelease(list_ref);
        }

        // 2. Enumerate AX windows per-pid IN PARALLEL.
        // Each app's AX request is an independent IPC call — concurrent calls to
        // different apps don't interfere. Sequential queries take ~130ms × N apps;
        // parallel reduces that to ~max(single app latency) ≈ 130-200ms.
        let onscreen_wids = std::sync::Arc::new(onscreen_wids);
        // Never enumerate clx's own windows. Operating on them (e.g. AX frame-set
        // during Space+C arrange) routes through in-process AppKit, which asserts
        // "Must only be used from the main thread" and SIGTRAPs — arrange runs on
        // a worker thread. Cross-process AX is serviced in the target app, so this
        // only affects our own overlays. Excluding our pid also keeps clx's
        // overlays out of the Space+Z cycle.
        let own_pid = std::process::id() as i64;
        let mut handles: Vec<(usize, std::thread::JoinHandle<Vec<WindowEntry>>)> = Vec::new();
        for (order, &pid) in ordered_pids.iter().enumerate() {
            if pid == own_pid {
                continue;
            }
            if !seen_pids.insert(pid) {
                continue;
            }
            let ow = std::sync::Arc::clone(&onscreen_wids);
            let bm = std::sync::Arc::clone(&bounds_map);
            handles.push((
                order,
                std::thread::spawn(move || unsafe {
                    collect_windows_for_pid(pid, &ow, &bm, main_display)
                }),
            ));
        }

        // Collect results preserving z-order (ordered_pids order).
        let mut ordered: Vec<(usize, Vec<WindowEntry>)> = handles
            .into_iter()
            .filter_map(|(order, h)| h.join().ok().map(|e| (order, e)))
            .collect();
        ordered.sort_by_key(|(i, _)| *i);
        let entries: Vec<WindowEntry> = ordered.into_iter().flat_map(|(_, e)| e).collect();

        // Keep z-order from CGWindowList (front-to-back, most recently used first).
        // Don't sort — natural order is what Alt+Tab uses.

        // Dedup phantom tab entries: Chrome (and other tabbed apps) expose
        // every tab as a separate AX window with the same screen position.
        // Cycling onto a non-foreground tab silently focuses nothing visible
        // — the user perceives it as "Space+Z went to an invisible window".
        // Keep only the first (topmost in z-order) entry per (pid, cx, cy).
        let mut seen_positions = std::collections::HashSet::<(i64, i64, i64)>::new();
        let entries: Vec<WindowEntry> = entries
            .into_iter()
            .filter(|w| {
                // Windows whose wid wasn't in bounds_map get (0.0, 0.0). Don't
                // collapse those — we have no positional signal to dedup by.
                if w.cx == 0.0 && w.cy == 0.0 {
                    return true;
                }
                // Round to whole pixels — float NaN/precision noise breaks Hash.
                let key = (w.pid, w.cx.round() as i64, w.cy.round() as i64);
                seen_positions.insert(key)
            })
            .collect();

        entries
    }
}

/// Set an AX window's position and size using the Accessibility API.
/// Creates AXValue objects for CGPoint (position) and CGSize (size) and sets
/// the AXPosition and AXSize attributes on the window element.
unsafe fn ax_set_window_frame(win: AXUIElementRef, x: f64, y: f64, w: f64, h: f64) {
    // kAXValueCGPointType = 1, kAXValueCGSizeType = 2
    #[repr(C)]
    struct CGSizeRaw {
        width: f64,
        height: f64,
    }

    let point = CGPoint::new(x, y);
    let size = CGSizeRaw {
        width: w,
        height: h,
    };

    let ax_pos = AXValueCreate(1, &point as *const _ as *const std::ffi::c_void);
    if !ax_pos.is_null() {
        let attr = CFString::new("AXPosition");
        AXUIElementSetAttributeValue(
            win,
            attr.as_concrete_TypeRef() as CFStringRefRaw,
            ax_pos as *const _,
        );
        CFRelease(ax_pos as *const _);
    }

    let ax_size = AXValueCreate(2, &size as *const _ as *const std::ffi::c_void);
    if !ax_size.is_null() {
        let attr = CFString::new("AXSize");
        AXUIElementSetAttributeValue(
            win,
            attr.as_concrete_TypeRef() as CFStringRefRaw,
            ax_size as *const _,
        );
        CFRelease(ax_size as *const _);
    }
}

/// Find the AXUIElement in an app's window array matching `entry`.
/// Tries window_id first, then title, then index. Returns raw pointer (not retained).
unsafe fn find_ax_window(
    arr: CFArrayRef,
    count: usize,
    entry: &WindowEntry,
) -> *const std::ffi::c_void {
    extern "C" {
        fn CFArrayGetValueAtIndex(arr: CFArrayRef, idx: isize) -> *const std::ffi::c_void;
        fn _AXUIElementGetWindow(element: AXUIElementRef, wid: *mut u32) -> i32;
    }
    // Primary: match by CGWindowID.
    if entry.window_id != 0 {
        for wi in 0..count {
            let win = CFArrayGetValueAtIndex(arr, wi as isize);
            if win.is_null() {
                continue;
            }
            let mut wid: u32 = 0;
            _AXUIElementGetWindow(win as AXUIElementRef, &mut wid);
            if wid == entry.window_id {
                return win;
            }
        }
    }
    // Fallback: match by title.
    if !entry.title.is_empty() {
        for wi in 0..count {
            let win = CFArrayGetValueAtIndex(arr, wi as isize);
            if win.is_null() {
                continue;
            }
            if ax_window_title(win as *mut _) == entry.title {
                return win;
            }
        }
    }
    // Last resort: by index.
    if entry.window_index < count {
        return CFArrayGetValueAtIndex(arr, entry.window_index as isize);
    }
    std::ptr::null()
}

/// Collect AXUIElementRef handles for the windows to arrange on the given display,
/// with their CGWindowIDs, in the configured order.
/// The returned refs are retained — caller must CFRelease each one.
/// Takes a pre-built window list to avoid a redundant list_all_windows() call.
fn get_all_ax_window_refs_stable(
    display_id: u32,
    all_windows: &[WindowEntry],
) -> Vec<(AXUIElementRef, u32)> {
    unsafe {
        extern "C" {
            fn CFRetain(cf: *const std::ffi::c_void) -> *const std::ffi::c_void;
        }

        let mut entries: Vec<WindowEntry> = all_windows
            .iter()
            .filter(|w| w.display_id == display_id && w.arranges)
            .cloned()
            .collect();
        sort_windows_by_order(&mut entries, &get_arrange_order());

        let mut refs: Vec<(AXUIElementRef, u32)> = Vec::new();

        for entry in &entries {
            if let Some((app_ref, arr, count)) = ax_windows_for_pid(entry.pid as i32) {
                let win = find_ax_window(arr as CFArrayRef, count, entry);
                if !win.is_null() {
                    CFRetain(win);
                    refs.push((win as AXUIElementRef, entry.window_id));
                }
                CFRelease(arr as *const _);
                CFRelease(app_ref as *const _);
            }
        }

        refs
    }
}

/// Activate a specific window: bring the app to front, then raise the specific window.
fn activate_window(entry: &WindowEntry) {
    // No eprintln here — called from CGEventTap callback; blocking stderr deadlocks the event tap.
    unsafe {
        // 1. Activate the app
        let cls = objc_getClass(b"NSRunningApplication\0".as_ptr() as *const _);
        if cls.is_null() {
            return;
        }
        let sel_running =
            sel_registerName(b"runningApplicationWithProcessIdentifier:\0".as_ptr() as *const _);
        let app: *mut std::ffi::c_void = {
            let f: extern "C" fn(
                *mut std::ffi::c_void,
                *mut std::ffi::c_void,
                i32,
            ) -> *mut std::ffi::c_void = std::mem::transmute(objc_msgSend as *const ());
            f(cls, sel_running, entry.pid as i32)
        };
        if !app.is_null() {
            let sel_activate = sel_registerName(b"activateWithOptions:\0".as_ptr() as *const _);
            let f: extern "C" fn(*mut std::ffi::c_void, *mut std::ffi::c_void, u64) -> bool =
                std::mem::transmute(objc_msgSend as *const ());
            // NSApplicationActivateAllWindows (1) | NSApplicationActivateIgnoringOtherApps (2) = 3
            f(app, sel_activate, 3);
        }

        // (no eprintln in CGEventTap callback path)
        // 2. Raise the specific window via AXUIElement — match by window_id (CGWindowID).
        if let Some((app_ref, arr, count)) = ax_windows_for_pid(entry.pid as i32) {
            let target = find_ax_window(arr as CFArrayRef, count, entry);
            if !target.is_null() {
                let cf_true: *const std::ffi::c_void = {
                    extern "C" {
                        #[allow(non_upper_case_globals)]
                        static kCFBooleanTrue: *const std::ffi::c_void;
                    }
                    kCFBooleanTrue
                };

                // Set AXMain FIRST — tells the app which window should be main.
                let attr_main = CFString::new("AXMain");
                AXUIElementSetAttributeValue(
                    target as AXUIElementRef,
                    attr_main.as_concrete_TypeRef() as CFStringRefRaw,
                    cf_true,
                );

                // AXRaise brings the window to front within the app.
                let action = CFString::new("AXRaise");
                AXUIElementPerformAction(
                    target as AXUIElementRef,
                    action.as_concrete_TypeRef() as CFStringRefRaw,
                );

                // Set AXFocused to give keyboard focus.
                let attr_focused = CFString::new("AXFocused");
                AXUIElementSetAttributeValue(
                    target as AXUIElementRef,
                    attr_focused.as_concrete_TypeRef() as CFStringRefRaw,
                    cf_true,
                );

                // Re-activate the app AFTER raising — this forces macOS to
                // redraw the window stack with our target on top.
                if !app.is_null() {
                    let sel_act2 = sel_registerName(b"activateWithOptions:\0".as_ptr() as *const _);
                    let f: extern "C" fn(
                        *mut std::ffi::c_void,
                        *mut std::ffi::c_void,
                        u64,
                    ) -> bool = std::mem::transmute(objc_msgSend as *const ());
                    f(app, sel_act2, 3);
                }
            }
            CFRelease(arr as *const _);
            CFRelease(app_ref as *const _);
        }
    }
}

/// Tag value written to EVENT_SOURCE_USER_DATA on injected events so the
/// hook callback can recognise and pass them through.
pub const SELF_INJECT_TAG: i64 = 0x434C5831; // "CLX1"

/// Compute the bounding rectangle (union) of all active displays.
/// Returns `(min_x, min_y, max_x, max_y)` in global (Quartz) coordinates.
/// Falls back to the main display bounds if enumeration fails.
fn screen_bounds() -> (f64, f64, f64, f64) {
    let displays = CGDisplay::active_displays().unwrap_or_default();
    if displays.is_empty() {
        let main = CGDisplay::main().bounds();
        return (
            main.origin.x,
            main.origin.y,
            main.origin.x + main.size.width,
            main.origin.y + main.size.height,
        );
    }
    let mut min_x = f64::MAX;
    let mut min_y = f64::MAX;
    let mut max_x = f64::MIN;
    let mut max_y = f64::MIN;
    for id in displays {
        let r = CGDisplay::new(id).bounds();
        min_x = min_x.min(r.origin.x);
        min_y = min_y.min(r.origin.y);
        max_x = max_x.max(r.origin.x + r.size.width);
        max_y = max_y.max(r.origin.y + r.size.height);
    }
    (min_x, min_y, max_x, max_y)
}

/// Get the visible work area (excluding menu bar and Dock) in Quartz coordinates.
/// Returns `(x, y, width, height)`.
/// Uses NSScreen.mainScreen.visibleFrame, converted from AppKit (y-up) to Quartz (y-down).
fn visible_work_area() -> (f64, f64, f64, f64) {
    unsafe {
        let cls = objc_getClass(b"NSScreen\0".as_ptr() as *const _);
        if cls.is_null() {
            // Fallback to full screen bounds
            let (min_x, min_y, max_x, max_y) = screen_bounds();
            return (min_x, min_y, max_x - min_x, max_y - min_y);
        }
        let sel_main = sel_registerName(b"mainScreen\0".as_ptr() as *const _);
        let screen: *mut std::ffi::c_void = {
            let f: extern "C" fn(
                *mut std::ffi::c_void,
                *mut std::ffi::c_void,
            ) -> *mut std::ffi::c_void = std::mem::transmute(objc_msgSend as *const ());
            f(cls, sel_main)
        };
        if screen.is_null() {
            let (min_x, min_y, max_x, max_y) = screen_bounds();
            return (min_x, min_y, max_x - min_x, max_y - min_y);
        }

        // NSScreen.frame (full screen in AppKit coords, y-up from bottom-left)
        let sel_frame = sel_registerName(b"frame\0".as_ptr() as *const _);
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct NSRect {
            x: f64,
            y: f64,
            w: f64,
            h: f64,
        }

        // On ARM64 macOS, NSRect return uses normal struct return convention
        #[cfg(target_arch = "aarch64")]
        let full: NSRect = {
            let f: extern "C" fn(*mut std::ffi::c_void, *mut std::ffi::c_void) -> NSRect =
                std::mem::transmute(objc_msgSend as *const ());
            f(screen, sel_frame)
        };
        #[cfg(target_arch = "x86_64")]
        let full: NSRect = {
            extern "C" {
                fn objc_msgSend_stret(
                    ret: *mut NSRect,
                    receiver: *mut std::ffi::c_void,
                    sel: *mut std::ffi::c_void,
                );
            }
            let mut r = NSRect {
                x: 0.0,
                y: 0.0,
                w: 0.0,
                h: 0.0,
            };
            objc_msgSend_stret(&mut r, screen, sel_frame);
            r
        };

        // NSScreen.visibleFrame (excluding menu bar & Dock, AppKit coords)
        let sel_visible = sel_registerName(b"visibleFrame\0".as_ptr() as *const _);
        #[cfg(target_arch = "aarch64")]
        let vis: NSRect = {
            let f: extern "C" fn(*mut std::ffi::c_void, *mut std::ffi::c_void) -> NSRect =
                std::mem::transmute(objc_msgSend as *const ());
            f(screen, sel_visible)
        };
        #[cfg(target_arch = "x86_64")]
        let vis: NSRect = {
            extern "C" {
                fn objc_msgSend_stret(
                    ret: *mut NSRect,
                    receiver: *mut std::ffi::c_void,
                    sel: *mut std::ffi::c_void,
                );
            }
            let mut r = NSRect {
                x: 0.0,
                y: 0.0,
                w: 0.0,
                h: 0.0,
            };
            objc_msgSend_stret(&mut r, screen, sel_visible);
            r
        };

        // Convert AppKit coords (y-up, origin at bottom-left) to Quartz (y-down, origin at top-left).
        // Quartz y = full_height - appkit_y - rect_height
        let quartz_x = vis.x;
        let quartz_y = (full.y + full.h) - vis.y - vis.h;

        // eprintln!("[CLX] work area: x={} y={} w={} h={} (screen: {}x{})",
        //     quartz_x, quartz_y, vis.w, vis.h, full.w, full.h);

        (quartz_x, quartz_y, vis.w, vis.h)
    }
}

/// Get the visible work area for a specific display (by CGDirectDisplayID).
/// Iterates NSScreen.screens to find the matching screen, falls back to mainScreen.
fn visible_work_area_for_display(target_display_id: u32) -> (f64, f64, f64, f64) {
    unsafe {
        let cls = objc_getClass(b"NSScreen\0".as_ptr() as *const _);
        if cls.is_null() {
            return visible_work_area();
        }

        let sel_screens = sel_registerName(b"screens\0".as_ptr() as *const _);
        let screens_arr: *mut std::ffi::c_void = {
            let f: extern "C" fn(
                *mut std::ffi::c_void,
                *mut std::ffi::c_void,
            ) -> *mut std::ffi::c_void = std::mem::transmute(objc_msgSend as *const ());
            f(cls, sel_screens)
        };
        if screens_arr.is_null() {
            return visible_work_area();
        }

        let sel_count = sel_registerName(b"count\0".as_ptr() as *const _);
        let sel_obj_at = sel_registerName(b"objectAtIndex:\0".as_ptr() as *const _);
        let sel_desc = sel_registerName(b"deviceDescription\0".as_ptr() as *const _);
        let sel_obj_for_key = sel_registerName(b"objectForKey:\0".as_ptr() as *const _);
        let sel_uint = sel_registerName(b"unsignedIntValue\0".as_ptr() as *const _);

        let n: usize = {
            let f: extern "C" fn(*mut std::ffi::c_void, *mut std::ffi::c_void) -> usize =
                std::mem::transmute(objc_msgSend as *const ());
            f(screens_arr, sel_count)
        };

        let key_screen_number = CFString::new("NSScreenNumber");

        for idx in 0..n {
            let screen: *mut std::ffi::c_void = {
                let f: extern "C" fn(
                    *mut std::ffi::c_void,
                    *mut std::ffi::c_void,
                    usize,
                ) -> *mut std::ffi::c_void = std::mem::transmute(objc_msgSend as *const ());
                f(screens_arr, sel_obj_at, idx)
            };
            if screen.is_null() {
                continue;
            }

            // Get deviceDescription dictionary
            let desc: *mut std::ffi::c_void = {
                let f: extern "C" fn(
                    *mut std::ffi::c_void,
                    *mut std::ffi::c_void,
                ) -> *mut std::ffi::c_void = std::mem::transmute(objc_msgSend as *const ());
                f(screen, sel_desc)
            };
            if desc.is_null() {
                continue;
            }

            // Get NSScreenNumber from deviceDescription
            let num_obj: *mut std::ffi::c_void = {
                let f: extern "C" fn(
                    *mut std::ffi::c_void,
                    *mut std::ffi::c_void,
                    *const std::ffi::c_void,
                ) -> *mut std::ffi::c_void = std::mem::transmute(objc_msgSend as *const ());
                f(
                    desc,
                    sel_obj_for_key,
                    key_screen_number.as_concrete_TypeRef() as *const _,
                )
            };
            if num_obj.is_null() {
                continue;
            }

            let display_id: u32 = {
                let f: extern "C" fn(*mut std::ffi::c_void, *mut std::ffi::c_void) -> u32 =
                    std::mem::transmute(objc_msgSend as *const ());
                f(num_obj, sel_uint)
            };

            if display_id != target_display_id {
                continue;
            }

            // Found the matching screen — get its visibleFrame and frame.
            let sel_frame = sel_registerName(b"frame\0".as_ptr() as *const _);
            #[repr(C)]
            #[derive(Clone, Copy)]
            struct NSRect {
                x: f64,
                y: f64,
                w: f64,
                h: f64,
            }

            #[cfg(target_arch = "aarch64")]
            let full: NSRect = {
                let f: extern "C" fn(*mut std::ffi::c_void, *mut std::ffi::c_void) -> NSRect =
                    std::mem::transmute(objc_msgSend as *const ());
                f(screen, sel_frame)
            };
            #[cfg(target_arch = "x86_64")]
            let full: NSRect = {
                extern "C" {
                    fn objc_msgSend_stret(
                        ret: *mut NSRect,
                        receiver: *mut std::ffi::c_void,
                        sel: *mut std::ffi::c_void,
                    );
                }
                let mut r = NSRect {
                    x: 0.0,
                    y: 0.0,
                    w: 0.0,
                    h: 0.0,
                };
                objc_msgSend_stret(&mut r, screen, sel_frame);
                r
            };

            let sel_visible = sel_registerName(b"visibleFrame\0".as_ptr() as *const _);
            #[cfg(target_arch = "aarch64")]
            let vis: NSRect = {
                let f: extern "C" fn(*mut std::ffi::c_void, *mut std::ffi::c_void) -> NSRect =
                    std::mem::transmute(objc_msgSend as *const ());
                f(screen, sel_visible)
            };
            #[cfg(target_arch = "x86_64")]
            let vis: NSRect = {
                extern "C" {
                    fn objc_msgSend_stret(
                        ret: *mut NSRect,
                        receiver: *mut std::ffi::c_void,
                        sel: *mut std::ffi::c_void,
                    );
                }
                let mut r = NSRect {
                    x: 0.0,
                    y: 0.0,
                    w: 0.0,
                    h: 0.0,
                };
                objc_msgSend_stret(&mut r, screen, sel_visible);
                r
            };

            let quartz_x = vis.x;
            let quartz_y = (full.y + full.h) - vis.y - vis.h;
            return (quartz_x, quartz_y, vis.w, vis.h);
        }

        // Fallback if display not found in NSScreen list.
        visible_work_area()
    }
}

// ── MacPlatform ──────────────────────────────────────────────────────────────

pub struct MacPlatform;

/// The event flag a modifier key sets while held; none for any other key.
fn modifier_flag(key: KeyCode) -> CGEventFlags {
    match key {
        KeyCode::LShift | KeyCode::RShift | KeyCode::Shift => CGEventFlags::CGEventFlagShift,
        KeyCode::LCtrl | KeyCode::RCtrl => CGEventFlags::CGEventFlagControl,
        KeyCode::LAlt | KeyCode::RAlt => CGEventFlags::CGEventFlagAlternate,
        KeyCode::LWin | KeyCode::RWin => CGEventFlags::CGEventFlagCommand,
        _ => CGEventFlags::CGEventFlagNull,
    }
}

/// Mouse buttons this process holds down, one bit per CGMouseButton number.
static HELD_BUTTONS: AtomicU8 = AtomicU8::new(0);

fn cg_button(button: MouseButton) -> CGMouseButton {
    match button {
        MouseButton::Left => CGMouseButton::Left,
        MouseButton::Right => CGMouseButton::Right,
        MouseButton::Middle => CGMouseButton::Center,
    }
}

/// The point on any of these displays (x, y, width, height) that is nearest.
/// Not on the box around all of them: the pointer cannot enter its gaps.
fn nearest_on_screen(displays: &[(f64, f64, f64, f64)], x: i32, y: i32) -> (i32, i32) {
    let (x, y) = (x as f64, y as f64);
    let inside = displays.iter().map(|&(left, top, w, h)| {
        (
            x.clamp(left, (left + w - 1.0).max(left)),
            y.clamp(top, (top + h - 1.0).max(top)),
        )
    });
    let far = |p: &(f64, f64)| (p.0 - x).hypot(p.1 - y);
    let (x, y) = inside
        .min_by(|a, b| far(a).total_cmp(&far(b)))
        .unwrap_or((x, y));
    (x as i32, y as i32)
}

/// How a movement is posted. While a button is down it has to be a "dragged"
/// event, or no application sees a drag.
fn movement(held: u8) -> (CGEventType, CGMouseButton) {
    let is_held = |b: CGMouseButton| held & (1 << b as u8) != 0;
    if is_held(CGMouseButton::Left) {
        (CGEventType::LeftMouseDragged, CGMouseButton::Left)
    } else if is_held(CGMouseButton::Right) {
        (CGEventType::RightMouseDragged, CGMouseButton::Right)
    } else if is_held(CGMouseButton::Center) {
        (CGEventType::OtherMouseDragged, CGMouseButton::Center)
    } else {
        (CGEventType::MouseMoved, CGMouseButton::Left)
    }
}

/// Post one movement. `false` if the event could not be made.
fn post_movement(from: Option<CGPoint>, to: CGPoint) -> bool {
    let held = HELD_BUTTONS.load(Ordering::SeqCst);
    let (kind, button) = movement(held);
    let Ok(event) = CGEvent::new_mouse_event(MacPlatform::source(), kind, to, button) else {
        return false;
    };
    if let Some(from) = from.filter(|_| held != 0) {
        // Not derived from the position, and some applications drag by these.
        let delta = |a: f64, b: f64| (b - a).round() as i64;
        event.set_integer_value_field(EventField::MOUSE_EVENT_DELTA_X, delta(from.x, to.x));
        event.set_integer_value_field(EventField::MOUSE_EVENT_DELTA_Y, delta(from.y, to.y));
    }
    MacPlatform::tag(&event);
    event.post(CGEventTapLocation::HID);
    true
}

/// Let go of every button that is down. For the start: a clx that was killed
/// cannot do it. The system does not tell who pressed a button, so this also
/// ends a drag that the owner makes at this moment.
pub fn release_stuck_buttons() {
    for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
        if MacPlatform.mouse_button_is_down(button) == Some(true) {
            eprintln!("[CLX] a mouse button was still down, releasing it");
            MacPlatform.mouse_button(button, false);
        }
    }
}

/// Let go of every button this process holds. For the end of the process.
pub fn release_held_buttons() {
    let held = HELD_BUTTONS.load(Ordering::SeqCst);
    for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
        if held & (1 << cg_button(button) as u8) != 0 {
            MacPlatform.mouse_button(button, false);
        }
    }
}

/// The combo that is down, and the modifiers that were held before. Nothing overlaps one.
static COMBO: Mutex<Option<(Stroke, CGEventFlags)>> = Mutex::new(None);

fn flags_of(mods: &[KeyCode]) -> CGEventFlags {
    mods.iter().fold(CGEventFlags::CGEventFlagNull, |flags, m| {
        flags | modifier_flag(*m)
    })
}

/// How to send `key` while `held` is held. One that is named after a character is wherever the
/// keyboard layout has it.
fn stroke(key: KeyCode, held: CGEventFlags) -> Option<Stroke> {
    match key.character() {
        Some(c) => layout::find(c, held),
        None => keycode_to_cg_keycode(key).map(|code| Stroke {
            code,
            flags: held,
            keyboard: None,
        }),
    }
}

impl MacPlatform {
    pub fn new() -> Self {
        // Pre-spawn clx-prompt daemon so the Tauri WebView is warm before first Space+B.
        std::thread::spawn(|| crate::brainstorm_overlay::spawn_prompt_daemon());
        // Pre-warm window list cache so Space+Z / Space+C feel instant from first press.
        start_window_cache_warmer();
        Self
    }

    /// Create an event source for synthetic events.
    fn source() -> CGEventSource {
        CGEventSource::new(CGEventSourceStateID::CombinedSessionState)
            .expect("failed to create CGEventSource")
    }

    /// Tag an event so our hook knows it's self-injected.
    fn tag(event: &CGEvent) {
        event.set_integer_value_field(EventField::EVENT_SOURCE_USER_DATA, SELF_INJECT_TAG);
    }

    /// A key event that carries a character instead of a key position.
    fn char_event(ch: char, down: bool) {
        Self::text_event(0, Some(ch), down);
    }

    /// The same for what a script types. Browsers ignore a new line that comes as a character.
    fn typed_event(ch: char, down: bool) {
        match (ch, keycode_to_cg_keycode(KeyCode::Enter)) {
            ('\n', Some(enter)) => Self::text_event(enter, None, down),
            _ => Self::char_event(ch, down),
        }
    }

    fn text_event(cg_key: u16, ch: Option<char>, down: bool) {
        let Ok(event) = CGEvent::new_keyboard_event(Self::source(), cg_key, down) else {
            return;
        };
        if let Some(ch) = ch.filter(|_| down) {
            let mut buffer = [0u16; 2];
            let utf16 = ch.encode_utf16(&mut buffer);
            unsafe {
                extern "C" {
                    fn CGEventKeyboardSetUnicodeString(
                        event: *mut std::ffi::c_void,
                        len: u64,
                        str: *const u16,
                    );
                }
                use foreign_types::ForeignType;
                CGEventKeyboardSetUnicodeString(
                    event.as_ptr() as *mut _,
                    utf16.len() as u64,
                    utf16.as_ptr(),
                );
            }
        }
        // Without explicit flags the event inherits the session's modifier state, which
        // can still hold the Cmd of a combo posted just before: the text then arrives as
        // a shortcut and is lost.
        event.set_flags(CGEventFlags::CGEventFlagNull);
        Self::tag(&event);
        event.post(CGEventTapLocation::HID);
    }

    /// Post a key tap (down+up) with explicit modifier flags on the event.
    /// On macOS, modifier flags must be embedded in the CGEvent itself —
    /// sending separate key_down(Shift) + key_tap(Tab) doesn't work reliably.
    ///
    /// After the tap, post a flag-reset event so any synthetic modifier flags
    /// (e.g. shift added for P=Shift+Tab even when user isn't holding shift)
    /// don't leak into the OS's persistent modifier state. Without this reset,
    /// subsequent user keystrokes can be incorrectly interpreted as Shift+key.
    pub(crate) fn tap_with_flags(cg_key: u16, flags: CGEventFlags) {
        Self::tap_stroke(Stroke {
            code: cg_key,
            flags,
            keyboard: None,
        });
    }

    fn tap_stroke(key: Stroke) {
        let real_flags = Self::stroke_down(key);
        Self::stroke_up(key, real_flags);
    }

    /// Returns the modifiers that are really held, for [`Self::stroke_up`].
    fn stroke_down(key: Stroke) -> CGEventFlags {
        // Before the tap, because after it macOS can count the flags of the tap as held.
        let real_flags = Self::physical_mod_flags();
        Self::key_event(key, true, key.flags);
        real_flags
    }

    fn stroke_up(key: Stroke, real_flags: CGEventFlags) {
        Self::key_event(key, false, key.flags);
        // Reset modifier state to match the user's actual physical modifier
        // keys. We post one more key-up of the same key (a no-op since the key
        // is already up) carrying the real physical modifier flags. macOS uses
        // each event's flags to update its persistent modifier state, so this
        // clears any leaked synthetic modifiers.
        if real_flags != key.flags {
            Self::key_event(key, false, real_flags);
        }
    }

    fn key_event(key: Stroke, down: bool, flags: CGEventFlags) {
        let Ok(event) = CGEvent::new_keyboard_event(Self::source(), key.code, down) else {
            return;
        };
        event.set_flags(flags);
        // Programs ask the event for it, and where the symbols are depends on it.
        if let Some(keyboard) = key.keyboard {
            event.set_integer_value_field(EventField::KEYBOARD_EVENT_KEYBOARD_TYPE, keyboard);
        }
        Self::tag(&event);
        event.post(CGEventTapLocation::HID);
    }

    /// Tap a modifier by itself. Apps and input methods see only the flags
    /// change, so the press must carry the modifier's own flag and the release
    /// must drop it. Rime, for one, switches modes on a lone Shift.
    fn tap_modifier(cg_key: u16, held: CGEventFlags, own: CGEventFlags) {
        for (down, flags) in [(true, held | own), (false, held)] {
            if let Ok(event) = CGEvent::new_keyboard_event(Self::source(), cg_key, down) {
                event.set_flags(flags);
                Self::tag(&event);
                event.post(CGEventTapLocation::HID);
            }
        }
    }

    /// Compute CGEventFlags reflecting which modifier keys the user is
    /// physically holding right now (independent of any synthetic state).
    fn physical_mod_flags() -> CGEventFlags {
        let mut flags = CGEventFlags::CGEventFlagNull;
        unsafe {
            let s = CGEventSourceStateID::CombinedSessionState;
            // Shift: 0x38 left, 0x3C right
            if CGEventSourceKeyState(s, 0x38) || CGEventSourceKeyState(s, 0x3C) {
                flags = flags | CGEventFlags::CGEventFlagShift;
            }
            // Control: 0x3B left, 0x3E right
            if CGEventSourceKeyState(s, 0x3B) || CGEventSourceKeyState(s, 0x3E) {
                flags = flags | CGEventFlags::CGEventFlagControl;
            }
            // Option/Alt: 0x3A left, 0x3D right
            if CGEventSourceKeyState(s, 0x3A) || CGEventSourceKeyState(s, 0x3D) {
                flags = flags | CGEventFlags::CGEventFlagAlternate;
            }
            // Command: 0x37 left, 0x36 right
            if CGEventSourceKeyState(s, 0x37) || CGEventSourceKeyState(s, 0x36) {
                flags = flags | CGEventFlags::CGEventFlagCommand;
            }
        }
        flags
    }
}

/// Fire a single trackpad haptic tap via `NSHapticFeedbackManager`. Dispatched
/// to the main queue (AppKit). No-op on hardware without a Taptic Engine.
pub fn perform_haptic_tap() {
    use std::ffi::c_void;
    extern "C" {
        fn dispatch_async_f(queue: *mut c_void, ctx: *mut c_void, work: extern "C" fn(*mut c_void));
        fn dlsym(handle: *mut c_void, symbol: *const std::ffi::c_char) -> *mut c_void;
    }
    extern "C" fn do_haptic(_ctx: *mut c_void) {
        unsafe {
            let cls = objc_getClass(b"NSHapticFeedbackManager\0".as_ptr() as *const _);
            if cls.is_null() {
                return;
            }
            let performer = objc_msgSend(
                cls,
                sel_registerName(b"defaultPerformer\0".as_ptr() as *const _),
            );
            if performer.is_null() {
                return;
            }
            // -performFeedbackPattern:(NSInteger)pattern performanceTime:(NSUInteger)time
            // pattern: Generic = 0 · performanceTime: Now = 1
            let perform: extern "C" fn(*mut c_void, *mut c_void, i64, u64) =
                std::mem::transmute(objc_msgSend as *const ());
            perform(
                performer,
                sel_registerName(b"performFeedbackPattern:performanceTime:\0".as_ptr() as *const _),
                0,
                1,
            );
        }
    }
    unsafe {
        // RTLD_DEFAULT (-2) → the libdispatch main-queue global.
        let main_q = dlsym(
            -2isize as *mut c_void,
            b"_dispatch_main_q\0".as_ptr() as *const _,
        );
        dispatch_async_f(main_q, std::ptr::null_mut(), do_haptic);
    }
}

impl Platform for MacPlatform {
    fn arrange_preference_changed(&self) {
        crate::prefs::save_arrange_preference();
    }

    // ── Keyboard output ───────────────────────────────────────────────────────

    fn system_key_repeat_ms(&self) -> Option<u64> {
        // macOS stores KeyRepeat in units of ~15 ms (default 2 → 30 ms).
        let out = std::process::Command::new("defaults")
            .args(["read", "-g", "KeyRepeat"])
            .output()
            .ok()?;
        let s = String::from_utf8(out.stdout).ok()?;
        let units: u64 = s.trim().parse().ok()?;
        Some(units.saturating_mul(15))
    }

    fn key_down(&self, key: KeyCode) {
        // CapsLock: CGEvent does NOT toggle the OS AlphaShift state; only
        // physical HID input does. Under our hidutil remap the physical key
        // is gone, so the engine's single-tap-passthrough needs to use IOKit
        // to flip AlphaShift. We collapse down+up into one toggle on key_down
        // (and make key_up a no-op for CapsLock).
        if matches!(key, KeyCode::CapsLock) && crate::capslock_remap::is_applied() {
            crate::capslock_remap::toggle_caps_state();
            return;
        }
        if let Some(cg_key) = keycode_to_cg_keycode(key) {
            let source = Self::source();
            if let Ok(event) = CGEvent::new_keyboard_event(source, cg_key, true) {
                // Explicitly clear flags so residual modifier state from
                // tap_with_flags doesn't leak into plain key events.
                event.set_flags(CGEventFlags::CGEventFlagNull);
                Self::tag(&event);
                event.post(CGEventTapLocation::HID);
            }
        }
    }

    fn key_up(&self, key: KeyCode) {
        // See key_down: CapsLock toggle is performed via IOKit on key_down
        // when the remap is active, so the matching key_up is a no-op.
        if matches!(key, KeyCode::CapsLock) && crate::capslock_remap::is_applied() {
            return;
        }
        if let Some(cg_key) = keycode_to_cg_keycode(key) {
            let source = Self::source();
            if let Ok(event) = CGEvent::new_keyboard_event(source, cg_key, false) {
                event.set_flags(CGEventFlags::CGEventFlagNull);
                Self::tag(&event);
                event.post(CGEventTapLocation::HID);
            }
        }
    }

    fn is_key_physically_down(&self, key: KeyCode) -> bool {
        if let Some(cg_key) = keycode_to_cg_keycode(key) {
            unsafe { CGEventSourceKeyState(CGEventSourceStateID::CombinedSessionState, cg_key) }
        } else {
            false
        }
    }

    /// Tap a key with multiple modifiers — all flags set on the CGEvent itself.
    fn key_tap_with_mods(&self, key: KeyCode, mods: &[KeyCode], n: i32) {
        let Some(stroke) = stroke(key, flags_of(mods)) else {
            return;
        };
        for _ in 0..n.clamp(0, 128) {
            if key == KeyCode::CapsLock {
                // An event does not switch it, see `key_down`.
                crate::capslock_remap::toggle_caps_state();
            } else if key.is_modifier() {
                Self::tap_modifier(stroke.code, stroke.flags, modifier_flag(key));
            } else {
                Self::tap_stroke(stroke);
            }
        }
    }

    fn can_tap(&self, key: KeyCode, mods: &[KeyCode]) -> Result<(), String> {
        let why = match key {
            KeyCode::Insert => "a Mac has no Insert key",
            KeyCode::CapsLock if !mods.is_empty() => "CapsLock works only alone on a Mac",
            KeyCode::CapsLock if crate::capslock_remap::get_caps_state().is_none() => {
                "macOS does not let clx switch CapsLock"
            }
            _ => {
                let missing = key.character();
                let missing = missing.filter(|c| layout::find(*c, flags_of(mods)).is_none());
                let why = missing.map(|c| no_key_gives(c, !mods.is_empty(), true));
                return why.map_or(Ok(()), Err);
            }
        };
        Err(format!("not_supported: {why}"))
    }

    fn combo_down(&self, key: KeyCode, mods: &[KeyCode]) {
        // For these it makes no difference how long they are down.
        if key.is_modifier() || key == KeyCode::CapsLock {
            self.key_tap_with_mods(key, mods, 1);
        } else if let Some(stroke) = stroke(key, flags_of(mods)) {
            let real = Self::stroke_down(stroke);
            *COMBO.lock().unwrap_or_else(|e| e.into_inner()) = Some((stroke, real));
        }
    }

    fn combo_up(&self, _: KeyCode, _: &[KeyCode]) {
        // What went down, also if the layout has changed since.
        let combo = COMBO.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some((stroke, real)) = combo {
            Self::stroke_up(stroke, real);
        }
    }

    fn text_down(&self, one: &str) {
        // Of several code points only the last one stays down.
        let last = one.char_indices().last().map_or(0, |(at, _)| at);
        self.type_text(&one[..last]);
        one[last..].chars().for_each(|c| Self::typed_event(c, true));
    }

    fn text_up(&self, one: &str) {
        one.chars()
            .last()
            .into_iter()
            .for_each(|c| Self::typed_event(c, false));
    }

    /// Type a Unicode string by setting the string directly on CGEvents.
    fn type_text(&self, text: &str) {
        for ch in text.chars() {
            Self::char_event(ch, true);
            Self::char_event(ch, false);
        }
    }

    /// Shift+key — set CGEventFlagShift on the event itself.
    fn key_tap_shifted(&self, key: KeyCode) {
        if let Some(cg_key) = keycode_to_cg_keycode(key) {
            Self::tap_with_flags(cg_key, CGEventFlags::CGEventFlagShift);
        }
    }

    /// Cmd+key on macOS (Command, not Control).
    fn key_tap_cmd_or_ctrl(&self, key: KeyCode) {
        self.key_tap_with_mods(key, &[KeyCode::LWin], 1);
    }

    /// Modifier+key repeated n times with flags on each event.
    fn key_tap_n_with_mod(&self, mod_key: KeyCode, key: KeyCode, n: i32) {
        let flags = match mod_key {
            KeyCode::LShift | KeyCode::RShift | KeyCode::Shift => CGEventFlags::CGEventFlagShift,
            KeyCode::LCtrl | KeyCode::RCtrl => CGEventFlags::CGEventFlagControl,
            KeyCode::LAlt | KeyCode::RAlt => CGEventFlags::CGEventFlagAlternate,
            KeyCode::LWin | KeyCode::RWin => CGEventFlags::CGEventFlagCommand,
            _ => CGEventFlags::CGEventFlagNull,
        };
        if let Some(cg_key) = keycode_to_cg_keycode(key) {
            for _ in 0..n.clamp(0, 128) {
                Self::tap_with_flags(cg_key, flags);
            }
        }
    }

    // ── Mouse output ──────────────────────────────────────────────────────────

    fn mouse_move(&self, dx: i32, dy: i32) {
        let source = Self::source();
        // Get current mouse position.
        if let Ok(dummy) = CGEvent::new(source) {
            let loc = dummy.location();
            let new_x = loc.x + dx as f64;
            let new_y = loc.y + dy as f64;

            // Clamp to union of all display bounds so the cursor can't leave the screen.
            let (min_x, min_y, max_x, max_y) = screen_bounds();
            let new_loc = CGPoint::new(
                new_x.clamp(min_x, (max_x - 1.0).max(min_x)),
                new_y.clamp(min_y, (max_y - 1.0).max(min_y)),
            );

            post_movement(Some(loc), new_loc);
        }
    }

    fn mouse_move_to(&self, x: i32, y: i32) -> bool {
        let target = self.clamp_to_screens(x, y);
        let from = CGEvent::new(Self::source()).ok().map(|e| e.location());
        if !post_movement(from, CGPoint::new(target.0 as f64, target.1 as f64)) {
            return false;
        }

        // Posting is asynchronous, and `mouse_button` clicks wherever the
        // window server says the pointer is. Wait for it to arrive, or a click
        // straight after this lands on the old spot. The bound covers a target
        // in a gap between displays, which the pointer never reaches.
        let deadline = Instant::now() + std::time::Duration::from_millis(8);
        while self.cursor_pos() != Some(target) && Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
        true
    }

    fn clamp_to_screens(&self, x: i32, y: i32) -> (i32, i32) {
        let mut displays = CGDisplay::active_displays().unwrap_or_default();
        if displays.is_empty() {
            displays.push(CGDisplay::main().id);
        }
        let rects: Vec<_> = displays
            .into_iter()
            .map(|id| CGDisplay::new(id).bounds())
            .map(|r| (r.origin.x, r.origin.y, r.size.width, r.size.height))
            .collect();
        nearest_on_screen(&rects, x, y)
    }

    fn mouse_move_by(&self, dx: i32, dy: i32) {
        // `mouse_move` starts from where the window server says the pointer
        // is, which lags a move posted a moment ago.
        match self.cursor_pos() {
            Some((x, y)) => {
                self.mouse_move_to(x.saturating_add(dx), y.saturating_add(dy));
            }
            None => self.mouse_move(dx, dy),
        }
    }

    fn cursor_pos(&self) -> Option<(i32, i32)> {
        let loc = CGEvent::new(Self::source()).ok()?.location();
        Some((loc.x.floor() as i32, loc.y.floor() as i32))
    }

    fn front(&self) -> Result<Front, String> {
        crate::screen_read::front()
    }

    fn screen(&self) -> Result<Area, String> {
        Ok(crate::screen_read::screen())
    }

    fn read_ocr(&self, of: Scene, area: Area) -> Result<serde_json::Value, String> {
        crate::screen_read::texts(of, area)
    }

    fn picture(&self, of: Scene, area: Area) -> Result<String, String> {
        crate::screen_read::picture(of, area)
    }

    fn show_taken(&self, area: Area) {
        crate::sign::frame(area);
    }

    fn show_note(&self, text: &str, time: std::time::Duration) -> Result<(), String> {
        crate::sign::note(text, time);
        Ok(())
    }

    fn introduce_agents(&self, may_close: bool) {
        crate::agents::introduce(may_close);
    }

    fn read_tree(&self, beyond: bool) -> Result<String, String> {
        crate::tree::tree(beyond)
    }

    fn hit(&self, id: &str, x: i32, y: i32) -> Result<Hit, String> {
        crate::tree::hit(id, (x.into(), y.into()))
    }

    fn reveal(&self, id: &str) -> Result<(), String> {
        crate::tree::reveal(id)
    }

    fn pick(&self, id: &str) -> Result<(), String> {
        crate::tree::pick(id)
    }

    fn windows(&self) -> Result<Vec<Front>, String> {
        crate::programs::windows()
    }

    fn bring_to_front(&self, window: &Front) -> Result<(), String> {
        crate::programs::bring_to_front(window);
        Ok(())
    }

    fn open_app(&self, name: &str) -> Result<Box<dyn Fn() -> bool>, String> {
        crate::programs::open(name)
    }

    /// Text goes out as characters, not as keys.
    fn can_type(&self, _text: &str) -> Result<(), String> {
        Ok(())
    }

    fn allows(&self, what: Access) -> Result<(), String> {
        // So that `serve_for_a_while` needs no change to the settings of the user.
        if cfg!(test) && std::env::var_os("CLX_DO_READ_IN_TEST").is_some() {
            return Ok(());
        }
        let allowed = crate::config_store::clx_do();
        crate::tray::show_clx_do(allowed);
        allowed.check(what, None)
    }

    fn able(&self, what: Access) -> Result<(), String> {
        crate::permission::able(what)
    }

    fn scroll_v(&self, delta: i32) {
        let source = Self::source();
        if let Ok(event) = CGEvent::new_scroll_event(source, ScrollEventUnit::PIXEL, 1, delta, 0, 0)
        {
            Self::tag(&event);
            event.post(CGEventTapLocation::HID);
        }
    }

    fn scroll_h(&self, delta: i32) {
        let source = Self::source();
        if let Ok(event) = CGEvent::new_scroll_event(source, ScrollEventUnit::PIXEL, 2, 0, delta, 0)
        {
            Self::tag(&event);
            event.post(CGEventTapLocation::HID);
        }
    }

    fn ready_to_press(&self) {
        *LAST_PRESS.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn mouse_button(&self, button: MouseButton, pressed: bool) {
        let source = Self::source();
        // Get current position.
        let loc = if let Ok(dummy) = CGEvent::new(source.clone()) {
            dummy.location()
        } else {
            CGPoint::new(0.0, 0.0)
        };

        let event_type = match (button, pressed) {
            (MouseButton::Left, true) => CGEventType::LeftMouseDown,
            (MouseButton::Left, false) => CGEventType::LeftMouseUp,
            (MouseButton::Right, true) => CGEventType::RightMouseDown,
            (MouseButton::Right, false) => CGEventType::RightMouseUp,
            (MouseButton::Middle, true) => CGEventType::OtherMouseDown,
            (MouseButton::Middle, false) => CGEventType::OtherMouseUp,
        };

        let bit = 1 << cg_button(button) as u8;
        let nth = clicks(cg_button(button) as u32, pressed, loc);
        if let Ok(event) = CGEvent::new_mouse_event(source, event_type, loc, cg_button(button)) {
            event.set_integer_value_field(EventField::MOUSE_EVENT_CLICK_STATE, nth);
            // Marked as held before it is, and until it no longer is.
            if pressed {
                HELD_BUTTONS.fetch_or(bit, Ordering::SeqCst);
            }
            Self::tag(&event);
            event.post(CGEventTapLocation::HID);
            if !pressed {
                HELD_BUTTONS.fetch_and(!bit, Ordering::SeqCst);
            }
        }
    }

    fn mouse_button_is_down(&self, button: MouseButton) -> Option<bool> {
        let session = CGEventSourceStateID::CombinedSessionState;
        Some(unsafe { CGEventSourceButtonState(session, cg_button(button) as u32) })
    }

    // ── Desktops ──────────────────────────────────────────────────────────────

    fn switch_to_desktop(&self, idx: u32) {
        crate::spaces::show_number(idx.clamp(1, 10) as usize);
    }

    fn move_window_to_desktop(&self, idx: u32) {
        crate::spaces::take_to_number(idx.clamp(1, 10) as usize);
    }

    // ── Window management: use Cmd shortcuts on macOS ──────────────────────────

    fn cycle_windows(&self, dir: i32) {
        if crate::spaces::busy() {
            return;
        }
        let bench_total = Instant::now();
        let mut guard = CYCLE.lock().unwrap();

        let now = Instant::now();
        // 1s TTL — position-based ordering needs reasonably fresh coordinates.
        let stale = guard
            .as_ref()
            .map_or(true, |s| now.duration_since(s.last_use).as_millis() > 1000);

        if stale {
            let t0 = Instant::now();
            let mut windows = list_windows_here();
            eprintln!(
                "[BENCH clx+z] list_all_windows: {}ms ({} windows)",
                t0.elapsed().as_millis(),
                windows.len()
            );
            if windows.is_empty() {
                *guard = None;
                drop(guard);
                crate::spaces::step(dir);
                return;
            }

            let t1 = Instant::now();
            let front_wid = frontmost_window_id();
            eprintln!(
                "[BENCH clx+z] frontmost_window_id: {}ms",
                t1.elapsed().as_millis()
            );

            // Sort by configured position-based order (read from cached static,
            // NOT from disk — ticker thread must not do file I/O or eprintln).
            let order = get_cycle_order();
            sort_for_cycle(&mut windows, &order, &displays_in_order());

            // Try to find the currently focused window in the new list.
            let prev_wid = guard.as_ref().map_or(0, |s| s.last_activated_wid);
            let anchor_wid = if prev_wid != 0 { prev_wid } else { front_wid };
            let start_idx = windows
                .iter()
                .position(|w| w.window_id == anchor_wid)
                .or_else(|| windows.iter().position(|w| w.window_id == front_wid))
                .unwrap_or(0);

            *guard = Some(CycleState {
                windows,
                index: start_idx,
                last_use: now,
                last_activated_wid: anchor_wid,
            });
        }

        let state = guard.as_mut().unwrap();
        state.last_use = now;
        let len = state.windows.len();
        if len == 0 {
            return;
        }

        // Detect external window switches (mouse click, Cmd+Tab, etc.).
        let front_wid = frontmost_window_id();
        let current_idx = if front_wid == state.last_activated_wid {
            state.index.min(len - 1)
        } else {
            cycle_position(&state.windows, state.index, front_wid)
        };

        // After the last window comes the next desktop, or the first window where there is
        // no other desktop with a window.
        let next_idx = match next_in_cycle(current_idx, dir, len) {
            Some(next) => next,
            None if crate::spaces::step(dir) => return,
            None => edge_of_cycle(dir, len),
        };

        state.index = next_idx;
        state.last_activated_wid = state.windows[next_idx].window_id;
        let entry = state.windows[next_idx].clone();
        drop(guard);

        let t_act = Instant::now();
        activate_window(&entry);
        eprintln!(
            "[BENCH clx+z] activate_window: {}ms | total: {}ms",
            t_act.elapsed().as_millis(),
            bench_total.elapsed().as_millis()
        );
    }

    fn arrange_windows(&self, mode: ArrangeMode) {
        // With C right after a number the windows of the new desktop are meant.
        while crate::spaces::busy() {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let bench_total = Instant::now();
        // Remember the cycle's current window so we can restore focus after arrange.
        let restore_entry = if let Ok(mut guard) = CYCLE.lock() {
            if let Some(ref mut s) = *guard {
                s.last_use = Instant::now();
                let idx = s.index;
                if idx < s.windows.len() {
                    Some(s.windows[idx].clone())
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        // Group windows by display so each display arranges independently.
        let t0 = Instant::now();
        let all_windows = list_windows_here();
        eprintln!(
            "[BENCH clx+c] list_all_windows #1: {}ms ({} windows)",
            t0.elapsed().as_millis(),
            all_windows.len()
        );
        // A window of another desktop would lead back there.
        let is_here = |e: &WindowEntry| all_windows.iter().any(|w| w.window_id == e.window_id);
        let restore_entry = restore_entry.filter(is_here);
        // Without one the window in front stays in front, but it does not get the keyboard:
        // that can be in a window that is always on top, like the question of Space+B.
        let on_top = restore_entry
            .as_ref()
            .map_or_else(frontmost_window_id, |e| e.window_id);
        let mut displays: std::collections::HashMap<u32, Vec<&WindowEntry>> =
            std::collections::HashMap::new();
        for w in &all_windows {
            displays.entry(w.display_id).or_default().push(w);
        }

        let mut frames: Vec<(AXUIElementRef, f64, f64, f64, f64)> = Vec::new();
        let mut frame_wids: Vec<u32> = Vec::new();

        for (&display_id, _display_windows) in &displays {
            let t_ax = Instant::now();
            let windows = get_all_ax_window_refs_stable(display_id, &all_windows);
            eprintln!(
                "[BENCH clx+c] get_all_ax_window_refs_stable (display {}): {}ms ({} windows)",
                display_id,
                t_ax.elapsed().as_millis(),
                windows.len()
            );
            let n = windows.len();
            if n == 0 {
                continue;
            }

            let (ax, ay, aw, ah) = visible_work_area_for_display(display_id);
            frame_wids.extend(windows.iter().map(|(_, wid)| wid));

            match mode {
                ArrangeMode::Stacked => {
                    // Cascade the top-left corner as before, but snap every
                    // window's RIGHT edge to the display's right edge — so
                    // width shrinks per step instead of staying fixed.
                    let dx = 72.0_f64.min(aw / n as f64);
                    let dy = (48.0_f64 * 2.0 / 3.0).min(ah / n as f64);
                    let h = (ah / 2.0).max(ah - 2.0 * dy - (n as f64 - 2.0) * dy + dy);
                    for (k, (win, _)) in windows.iter().enumerate() {
                        let x = ax + dx * k as f64;
                        let y = ay + dy * k as f64;
                        let w = (ax + aw) - x; // right edge pinned to display right edge
                        frames.push((*win, x, y, w, h));
                    }
                }
                ArrangeMode::SideBySide => {
                    let cols = if aw <= ah {
                        let c = (n as f64).sqrt() as usize;
                        c.max(1)
                    } else {
                        let r = (n as f64).sqrt() as usize;
                        let r = r.max(1);
                        (n + r - 1) / r
                    };
                    let rows = (n + cols - 1) / cols;
                    let cell_w = aw / cols as f64;
                    let cell_h = ah / rows as f64;
                    for (k, (win, _)) in windows.iter().enumerate() {
                        let col = k % cols;
                        let row = k / cols;
                        let x = ax + col as f64 * cell_w;
                        let y = ay + row as f64 * cell_h;
                        frames.push((*win, x, y, cell_w, cell_h));
                    }
                }
            }
        }

        // Phase 2: Resize all windows in PARALLEL (each window is independent).
        // AX resize is slow (~20-50ms per window). Parallel = total time ≈ one window.
        {
            let t_resize = Instant::now();
            let handles: Vec<_> = frames
                .iter()
                .map(|&(win, x, y, w, h)| {
                    let win = win as usize; // cast to usize to make it Send
                    std::thread::spawn(move || {
                        let t = Instant::now();
                        unsafe {
                            ax_set_window_frame(win as *mut std::ffi::c_void, x, y, w, h);
                        }
                        t.elapsed().as_millis()
                    })
                })
                .collect();
            let times: Vec<u128> = handles.into_iter().filter_map(|h| h.join().ok()).collect();
            eprintln!(
                "[BENCH clx+c] parallel resize: {}ms wall | per-window: {:?}ms",
                t_resize.elapsed().as_millis(),
                times
            );
        }

        // Phase 3: Z-order — card deck fan-out from current window.
        // Current window = topmost, then alternating next/prev neighbors.
        // Example: windows [0,1,2,3,4], current=2 → raise order: 0,4,1,3,2 (2 raised last = top)
        //
        // The cycle also has windows that are not arranged, so match by window ID.
        let n = frames.len();
        let current_idx = frame_wids
            .iter()
            .position(|wid| *wid == on_top)
            .unwrap_or(0);

        // Build raise order: farthest from current first, current last (topmost).
        // Distance = |idx - current_idx|, raise in descending distance order.
        let mut z_order: Vec<usize> = (0..n).collect();
        z_order.sort_by(|&a, &b| {
            let da = (a as isize - current_idx as isize).unsigned_abs();
            let db = (b as isize - current_idx as isize).unsigned_abs();
            db.cmp(&da) // farthest first (raised first = bottom), closest last (raised last = top)
        });

        unsafe {
            for &idx in &z_order {
                let (win, _, _, _, _) = frames[idx];
                let attr = CFString::new("AXMain");
                AXUIElementSetAttributeValue(
                    win,
                    attr.as_concrete_TypeRef() as CFStringRefRaw,
                    core_foundation::boolean::CFBoolean::true_value().as_CFTypeRef(),
                );
                AXUIElementPerformAction(
                    win,
                    CFString::new("AXRaise").as_concrete_TypeRef() as CFStringRefRaw,
                );
            }

            // Release all retained refs.
            for &(win, _, _, _, _) in &frames {
                CFRelease(win as *const _);
            }
        }

        // Restore focus to the window that was active before arrange.
        if let Some(ref entry) = restore_entry {
            let t_act = Instant::now();
            activate_window(entry);
            eprintln!(
                "[BENCH clx+c] activate_window: {}ms",
                t_act.elapsed().as_millis()
            );
        }
        eprintln!(
            "[BENCH clx+c] total: {}ms",
            bench_total.elapsed().as_millis()
        );

        // Invalidate the cycle snapshot so Space+Z picks up new window positions.
        if let Ok(mut g) = CYCLE.lock() {
            *g = None;
        }
    }

    fn close_tab(&self) {
        self.key_tap_cmd_or_ctrl(KeyCode::W);
    }

    fn close_window(&self) {
        self.key_tap_cmd_or_ctrl(KeyCode::W);
    }

    fn kill_window(&self) {
        self.key_tap_cmd_or_ctrl(KeyCode::Q);
    }

    fn start_aec_mic(&self) -> Option<Box<dyn capslockx_core::platform::SystemAudioStream>> {
        match crate::voice_capture::VoiceCapture::new() {
            Ok(cap) => {
                if let Err(e) = cap.start() {
                    eprintln!("[CLX] VoiceProcessingIO start failed: {e}");
                    return None;
                }
                eprintln!("[CLX] VoiceProcessingIO mic with AEC started");
                Some(Box::new(cap))
            }
            Err(e) => {
                eprintln!("[CLX] VoiceProcessingIO unavailable: {e}, falling back to cpal");
                None
            }
        }
    }

    fn start_system_audio(&self) -> Option<Box<dyn capslockx_core::platform::SystemAudioStream>> {
        // Try Core Audio Taps first (macOS 14.2+, cleaner digital reference signal).
        match crate::audio_tap::AudioTapCapture::new() {
            Ok(cap) => {
                eprintln!("[CLX] system audio: using Core Audio Tap (digital reference)");
                return Some(Box::new(cap));
            }
            Err(e) => {
                eprintln!("[CLX] system audio: Core Audio Tap unavailable ({e}), falling back to ScreenCaptureKit");
            }
        }
        // Fallback: ScreenCaptureKit (macOS 12.3+).
        match crate::system_audio::SystemAudioCapture::new() {
            Ok(cap) => Some(Box::new(cap)),
            Err(e) => {
                eprintln!("[CLX] system audio: {e}");
                None
            }
        }
    }

    fn open_preferences(&self) {
        crate::prefs::open_preferences();
    }
    fn show_voice_overlay(&self) {
        crate::voice_overlay::show_overlay();
    }
    fn hide_voice_overlay(&self) {
        crate::voice_overlay::hide_overlay();
    }
    fn update_voice_overlay(
        &self,
        mic_levels: &[f32],
        mic_vad: bool,
        sys_levels: &[f32],
        sys_vad: bool,
    ) {
        crate::voice_overlay::push_dual_audio_levels(
            mic_levels, mic_vad, sys_levels, sys_vad, None,
        );
    }
    fn update_voice_subtitle(&self, text: &str) {
        crate::voice_overlay::push_audio_levels_with_text(&[], false, Some(text));
    }
    fn update_voice_subtitle_translation(&self, translation: &str) {
        crate::voice_overlay::push_translation(translation);
    }
    fn set_ptt_tray_state(&self, state: capslockx_core::platform::PttTrayState) {
        // Route PTT state changes to the otoji-tray menu-bar icon (via the
        // shared Unix datagram socket) instead of the CLX tray. The CLX tray
        // is reserved for CapsLock on/off; otoji owns voice/PTT visuals.
        use capslockx_core::modules::voice_otoji::{notify_tray, TrayState};
        use capslockx_core::platform::PttTrayState::*;
        let ts = match state {
            Idle => TrayState::Idle,
            Recording => TrayState::ListenSilent,
            Processing => TrayState::Decoding,
            NoteMode => TrayState::ListenSilent,
        };
        notify_tray(ts);
    }

    fn pid_has_window(&self, pid: i32) -> bool {
        has_window(pid)
    }

    fn haptic_feedback(&self) {
        crate::output::perform_haptic_tap();
    }

    fn get_selected_text(&self) -> String {
        unsafe {
            // Get the focused app's AXUIElement, then read AXSelectedText.
            let sys_wide = AXUIElementCreateApplication(0); // system-wide element
                                                            // Actually, use AXUIElementCreateSystemWide for the focused element.
            extern "C" {
                fn AXUIElementCreateSystemWide() -> AXUIElementRef;
            }
            let sys = AXUIElementCreateSystemWide();
            if sys.is_null() {
                return String::new();
            }

            // Get focused element.
            let attr_focused = CFString::new("AXFocusedUIElement");
            let mut focused: *mut std::ffi::c_void = std::ptr::null_mut();
            let err = AXUIElementCopyAttributeValue(
                sys,
                attr_focused.as_concrete_TypeRef() as CFStringRefRaw,
                &mut focused,
            );
            CFRelease(sys as *const _);
            if err != 0 || focused.is_null() {
                return String::new();
            }

            // Get selected text from focused element.
            let attr_sel = CFString::new("AXSelectedText");
            let mut value: *mut std::ffi::c_void = std::ptr::null_mut();
            let err = AXUIElementCopyAttributeValue(
                focused as AXUIElementRef,
                attr_sel.as_concrete_TypeRef() as CFStringRefRaw,
                &mut value,
            );
            CFRelease(focused as *const _);
            if err != 0 || value.is_null() {
                return String::new();
            }

            // Convert NSString to Rust string.
            let sel_utf8 = sel_registerName(b"UTF8String\0".as_ptr() as *const _);
            let f: extern "C" fn(
                *mut std::ffi::c_void,
                *mut std::ffi::c_void,
            ) -> *const std::ffi::c_char = std::mem::transmute(objc_msgSend as *const ());
            let cstr = f(value, sel_utf8);
            let result = if !cstr.is_null() {
                std::ffi::CStr::from_ptr(cstr)
                    .to_string_lossy()
                    .into_owned()
            } else {
                String::new()
            };
            CFRelease(value as *const _);
            result
        }
    }

    fn get_clipboard_text(&self) -> String {
        unsafe {
            let sel_gp = sel_registerName(b"generalPasteboard\0".as_ptr() as *const _);
            let sel_str = sel_registerName(b"stringForType:\0".as_ptr() as *const _);
            let sel_utf8 = sel_registerName(b"UTF8String\0".as_ptr() as *const _);
            let pb_cls = objc_getClass(b"NSPasteboard\0".as_ptr() as *const _);

            let f0: extern "C" fn(
                *mut std::ffi::c_void,
                *mut std::ffi::c_void,
            ) -> *mut std::ffi::c_void = std::mem::transmute(objc_msgSend as *const ());
            let pb = f0(pb_cls, sel_gp);
            if pb.is_null() {
                return String::new();
            }

            // NSString for type
            let ns_cls = objc_getClass(b"NSString\0".as_ptr() as *const _);
            let sel_with = sel_registerName(b"stringWithUTF8String:\0".as_ptr() as *const _);
            let f_ns: extern "C" fn(
                *mut std::ffi::c_void,
                *mut std::ffi::c_void,
                *const std::ffi::c_char,
            ) -> *mut std::ffi::c_void = std::mem::transmute(objc_msgSend as *const ());
            let ns_type = f_ns(
                ns_cls,
                sel_with,
                b"public.utf8-plain-text\0".as_ptr() as *const _,
            );

            let f1: extern "C" fn(
                *mut std::ffi::c_void,
                *mut std::ffi::c_void,
                *mut std::ffi::c_void,
            ) -> *mut std::ffi::c_void = std::mem::transmute(objc_msgSend as *const ());
            let ns_str = f1(pb, sel_str, ns_type);
            if ns_str.is_null() {
                return String::new();
            }

            let f_utf8: extern "C" fn(
                *mut std::ffi::c_void,
                *mut std::ffi::c_void,
            ) -> *const std::ffi::c_char = std::mem::transmute(objc_msgSend as *const ());
            let cstr = f_utf8(ns_str, sel_utf8);
            if cstr.is_null() {
                return String::new();
            }
            std::ffi::CStr::from_ptr(cstr)
                .to_string_lossy()
                .into_owned()
        }
    }

    fn set_clipboard_text(&self, text: &str) {
        unsafe {
            let sel_gp = sel_registerName(b"generalPasteboard\0".as_ptr() as *const _);
            let sel_clear = sel_registerName(b"clearContents\0".as_ptr() as *const _);
            let sel_set = sel_registerName(b"setString:forType:\0".as_ptr() as *const _);
            let pb_cls = objc_getClass(b"NSPasteboard\0".as_ptr() as *const _);

            let f0: extern "C" fn(
                *mut std::ffi::c_void,
                *mut std::ffi::c_void,
            ) -> *mut std::ffi::c_void = std::mem::transmute(objc_msgSend as *const ());
            let pb = f0(pb_cls, sel_gp);
            if pb.is_null() {
                return;
            }
            f0(pb, sel_clear);

            let ns_cls = objc_getClass(b"NSString\0".as_ptr() as *const _);
            let sel_with = sel_registerName(b"stringWithUTF8String:\0".as_ptr() as *const _);
            let f_ns: extern "C" fn(
                *mut std::ffi::c_void,
                *mut std::ffi::c_void,
                *const std::ffi::c_char,
            ) -> *mut std::ffi::c_void = std::mem::transmute(objc_msgSend as *const ());
            let ctext = std::ffi::CString::new(text).unwrap_or_default();
            let ns_str = f_ns(ns_cls, sel_with, ctext.as_ptr());
            let ns_type = f_ns(
                ns_cls,
                sel_with,
                b"public.utf8-plain-text\0".as_ptr() as *const _,
            );

            let f2: extern "C" fn(
                *mut std::ffi::c_void,
                *mut std::ffi::c_void,
                *mut std::ffi::c_void,
                *mut std::ffi::c_void,
            ) -> bool = std::mem::transmute(objc_msgSend as *const ());
            f2(pb, sel_set, ns_str, ns_type);
        }
    }

    fn toggle_keyboard_layout_hud(&self) {
        crate::keyboard_layout_overlay::toggle_overlay();
    }

    fn toggle_dark_mode(&self) {
        crate::dark_mode::toggle();
    }

    fn show_brainstorm_overlay(&self, text: &str) {
        crate::brainstorm_overlay::show_overlay(text);
    }

    fn hide_brainstorm_overlay(&self) {
        crate::brainstorm_overlay::hide_overlay();
    }

    fn show_prompt_input(&self, title: &str, message: &str, prefill: &str) -> Option<String> {
        // Non-modal panel — doesn't block the main run loop.
        // Voice overlay and other UI keeps updating while this is open.
        crate::brainstorm_overlay::show_prompt_panel(title, message, prefill)
    }
}

// Legacy modal prompt removed — now uses subprocess (clx-prompt).
#[allow(dead_code)]
fn _show_prompt_input_modal_legacy(title: &str, _message: &str, _prefill: &str) -> Option<String> {
    eprintln!("[CLX] legacy prompt not available, use clx-prompt subprocess");
    let _ = title;
    None
}

#[cfg(test)]
mod movement_tests {
    use super::*;

    #[test]
    fn a_point_in_a_gap_between_displays_goes_to_the_nearest_one() {
        let displays = [(0.0, 0.0, 1440.0, 900.0), (1440.0, -500.0, 1920.0, 1400.0)];
        let at = |x, y| nearest_on_screen(&displays, x, y);
        assert_eq!(at(1500, -400), (1500, -400));
        assert_eq!(at(1430, -131), (1440, -131));
        assert_eq!(at(100, -131), (100, 0));
        assert_eq!(at(99999, 99999), (3359, 899));
        assert_eq!(at(-50, 20), (0, 20));
    }

    #[test]
    fn a_movement_is_a_drag_while_a_button_is_down() {
        let kind = |held| movement(held).0 as u32;
        assert_eq!(kind(0b000), CGEventType::MouseMoved as u32);
        assert_eq!(kind(0b001), CGEventType::LeftMouseDragged as u32);
        assert_eq!(kind(0b010), CGEventType::RightMouseDragged as u32);
        assert_eq!(kind(0b100), CGEventType::OtherMouseDragged as u32);
        assert_eq!(kind(0b111), CGEventType::LeftMouseDragged as u32);
    }
}

#[cfg(test)]
mod arrange_tests {
    use super::{arranges, is_bubble};

    #[test]
    fn only_real_windows_are_arranged() {
        assert!(arranges("AXStandardWindow"));
        assert!(arranges("AXUnknown"), "a frameless window");
        assert!(arranges(""), "the app did not answer");
        assert!(!arranges("AXDialog"));
        assert!(!arranges("AXFloatingWindow"));
        assert!(is_bubble("AXUnknown", false), "Chrome's \"Restore pages?\"");
        assert!(!is_bubble("AXUnknown", true), "a frameless window");
        assert!(!is_bubble("AXStandardWindow", false), "Calculator");
    }
}

#[cfg(test)]
mod cycle_tests {
    use super::*;

    fn window(window_id: u32, display_id: u32, cx: f64, cy: f64) -> WindowEntry {
        WindowEntry {
            pid: 1,
            window_id,
            window_index: 0,
            title: String::new(),
            display_id,
            cx,
            cy,
            arranges: true,
        }
    }

    #[test]
    fn one_display_after_the_other() {
        // Display 9 is on the left. By height alone the two would mix.
        let mut windows = vec![
            window(1, 2, 2000.0, 100.0),
            window(2, 9, 300.0, 200.0),
            window(3, 2, 2000.0, 300.0),
            window(4, 9, 300.0, 50.0),
        ];
        sort_for_cycle(&mut windows, "y,x", &[9, 2]);
        let ids: Vec<u32> = windows.iter().map(|w| w.window_id).collect();
        assert_eq!(ids, [4, 2, 1, 3]);
    }

    #[test]
    fn a_dialog_in_front_does_not_lead_back() {
        let mut windows = vec![
            window(1, 1, 0.0, 0.0),
            window(2, 1, 0.0, 1.0),
            window(3, 1, 0.0, 2.0),
        ];
        windows[0].arranges = false;
        assert_eq!(cycle_position(&windows, 2, 1), 2, "the dialog of window 3");
        assert_eq!(
            cycle_position(&windows, 2, 2),
            1,
            "the user went to window 2"
        );
        assert_eq!(cycle_position(&windows, 2, 99), 2, "a bubble is in front");
        windows[0].pid = 5;
        assert_eq!(
            cycle_position(&windows, 2, 1),
            0,
            "the user went to another app"
        );
    }

    #[test]
    fn the_ends_of_a_desktop() {
        assert_eq!(next_in_cycle(0, 1, 2), Some(1));
        assert_eq!(next_in_cycle(1, 1, 2), None);
        assert_eq!(next_in_cycle(1, -1, 2), Some(0));
        assert_eq!(next_in_cycle(0, -1, 2), None);
        assert_eq!((edge_of_cycle(1, 3), edge_of_cycle(-1, 3)), (0, 2));
    }
}
