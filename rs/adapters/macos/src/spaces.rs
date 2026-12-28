//! Desktops (Spaces) for Space+Z: after the last window of a desktop it goes on with
//! the next desktop.
//!
//! macOS has no public API for desktops, and the private calls that set one confuse the
//! Dock. So this only *reads* them through SkyLight and switches as a user does, with
//! the system shortcut Ctrl+←/→. One worker thread does it, because a switch takes most
//! of a second and the keyboard hook must not wait.

use core_foundation::array::CFArray;
use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use core_graphics::display::CGDisplay;
use core_graphics::event::{CGEvent, CGEventFlags, CGEventTapLocation};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const KEY_LEFT: u16 = 123;
const KEY_RIGHT: u16 = 124;
/// How long one Ctrl+←/→ may take.
const STEP_TIMEOUT: Duration = Duration::from_millis(1500);

type Dict = CFDictionary<CFString, CFType>;

struct Sky {
    connection: i32,
    display_spaces: extern "C" fn(i32) -> *const c_void,
    windows_of_spaces: extern "C" fn(
        connection: i32,
        owner: u32,
        spaces: *const c_void,
        options: u32,
        set_tags: *mut u64,
        clear_tags: *mut u64,
    ) -> *const c_void,
}

fn sky() -> Option<&'static Sky> {
    static SKY: OnceLock<Option<Sky>> = OnceLock::new();
    SKY.get_or_init(|| unsafe {
        let path = c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight";
        let lib = libc::dlopen(path.as_ptr(), libc::RTLD_LAZY);
        if lib.is_null() {
            return None;
        }
        let find = |name: &std::ffi::CStr| {
            let symbol = libc::dlsym(lib, name.as_ptr());
            (!symbol.is_null()).then_some(symbol)
        };
        let connection: extern "C" fn() -> i32 = std::mem::transmute(find(c"SLSMainConnectionID")?);
        Some(Sky {
            connection: connection(),
            display_spaces: std::mem::transmute(find(c"SLSCopyManagedDisplaySpaces")?),
            windows_of_spaces: std::mem::transmute(find(c"SLSCopyWindowsWithOptionsAndTags")?),
        })
    })
    .as_ref()
}

/// The desktops of one display, or of all where they share them, in the order of
/// Mission Control. Full-screen apps count as desktops.
#[derive(Debug, Clone)]
struct Row {
    /// "Main", or the UUID of the display.
    display: String,
    spaces: Vec<u64>,
    current: usize,
}

fn rows() -> Vec<Row> {
    let Some(sky) = sky() else { return Vec::new() };
    let raw = (sky.display_spaces)(sky.connection);
    if raw.is_null() {
        return Vec::new();
    }
    let id = |space: &Dict| {
        let id = space.find(CFString::new("id64"))?;
        id.downcast::<CFNumber>()?.to_i64().map(|id| id as u64)
    };
    // The values are plain CFTypes, and only the system says what they are.
    let dict = |raw: *const c_void| -> Dict { unsafe { Dict::wrap_under_get_rule(raw as _) } };
    let displays: CFArray<Dict> = unsafe { CFArray::wrap_under_create_rule(raw as _) };
    let row = |display: &Dict| {
        let name = display.find(CFString::new("Display Identifier"))?;
        let current = id(&dict(
            display.find(CFString::new("Current Space"))?.as_CFTypeRef(),
        ))?;
        let list = display
            .find(CFString::new("Spaces"))?
            .downcast::<CFArray>()?;
        let spaces: Vec<u64> = list.iter().filter_map(|space| id(&dict(*space))).collect();
        Some(Row {
            display: name.downcast::<CFString>()?.to_string(),
            current: spaces.iter().position(|space| *space == current)?,
            spaces,
        })
    };
    displays
        .iter()
        .filter_map(|display| row(&display))
        .collect()
}

/// Which desktop each display shows after a step, best first, and only where a window
/// is. Displays switch together: desktop 2 is the second one of every display, and a
/// display with fewer desktops stays on its last.
fn steps(rows: &[Row], dir: i32, occupied: impl Fn(u64) -> bool) -> Vec<Vec<usize>> {
    let count = rows.iter().map(|row| row.spaces.len()).max().unwrap_or(0) as i32;
    let current = rows.iter().map(|row| row.current).max().unwrap_or(0) as i32;
    (1..count)
        .map(|n| (current + dir * n).rem_euclid(count) as usize)
        .map(|to| {
            rows.iter()
                .map(|row| to.min(row.spaces.len() - 1))
                .collect()
        })
        .filter(|to: &Vec<usize>| {
            let mut shown = rows.iter().zip(to).map(|(row, to)| row.spaces[*to]);
            shown.any(&occupied)
        })
        .collect()
}

/// The windows that show on a desktop, without the hidden and minimized ones.
fn windows_on(space: u64) -> Vec<u32> {
    const SHOWN: u32 = 2;
    let Some(sky) = sky() else { return Vec::new() };
    let spaces = CFArray::from_CFTypes(&[CFNumber::from(space as i64)]);
    let (list, mut set, mut clear) = (spaces.as_CFTypeRef(), 0, 0);
    let raw = (sky.windows_of_spaces)(sky.connection, 0, list, SHOWN, &mut set, &mut clear);
    if raw.is_null() {
        return Vec::new();
    }
    let windows: CFArray<CFNumber> = unsafe { CFArray::wrap_under_create_rule(raw as _) };
    let ids = windows.iter().filter_map(|window| window.to_i64());
    ids.map(|id| id as u32).collect()
}

/// Press Ctrl+←/→ until `display` shows its desktop number `to`.
fn go(display: &str, to: usize) -> bool {
    let current = || rows().into_iter().find(|row| row.display == display);
    for _ in 0..32 {
        let Some(row) = current() else { return false };
        if row.current == to {
            return true;
        }
        let key = if to > row.current {
            KEY_RIGHT
        } else {
            KEY_LEFT
        };
        for down in [true, false] {
            let source = CGEventSource::new(CGEventSourceStateID::CombinedSessionState);
            let event = source.and_then(|s| CGEvent::new_keyboard_event(s, key, down));
            let Ok(event) = event else { return false };
            // An arrow key carries these two flags on a real keyboard as well.
            event.set_flags(
                CGEventFlags::CGEventFlagControl
                    | CGEventFlags::CGEventFlagSecondaryFn
                    | CGEventFlags::CGEventFlagNumericPad,
            );
            crate::output::tag_event(&event);
            event.post(CGEventTapLocation::HID);
        }
        let begin = Instant::now();
        while current().is_some_and(|now| now.current == row.current) {
            if begin.elapsed() > STEP_TIMEOUT {
                eprintln!("[spaces] Ctrl+arrow did not switch the desktop. Is \"Move left/right a space\" on in the keyboard settings?");
                return false;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }
    false
}

extern "C" {
    fn CGDisplayCreateUUIDFromDisplayID(display: u32) -> *const c_void;
    fn CFUUIDCreateString(allocator: *const c_void, uuid: *const c_void) -> *const c_void;
    fn CFRelease(cf: *const c_void);
}

fn uuid(display: u32) -> Option<String> {
    unsafe {
        let uuid = CGDisplayCreateUUIDFromDisplayID(display);
        if uuid.is_null() {
            return None;
        }
        let text =
            CFString::wrap_under_create_rule(CFUUIDCreateString(std::ptr::null(), uuid) as _);
        CFRelease(uuid);
        Some(text.to_string())
    }
}

/// Show these desktops. The shortcut works on the display with the pointer, so with
/// more than one the pointer visits each and comes back.
fn show(rows: &[Row], to: &[usize]) -> bool {
    if let [row] = rows {
        return go(&row.display, to[0]);
    }
    let source = CGEventSource::new(CGEventSourceStateID::CombinedSessionState);
    let pointer = source.and_then(CGEvent::new).map(|event| event.location());
    let displays = CGDisplay::active_displays().unwrap_or_default();
    let mut all = true;
    for (row, to) in rows.iter().zip(to) {
        if row.current == *to {
            continue;
        }
        let is_it = |id: &&u32| uuid(**id).as_deref() == Some(row.display.as_str());
        let Some(id) = displays.iter().find(is_it) else {
            all = false;
            continue;
        };
        let mut middle = CGDisplay::new(*id).bounds();
        middle.origin.x += middle.size.width / 2.0;
        middle.origin.y += middle.size.height / 2.0;
        let _ = CGDisplay::warp_mouse_cursor_position(middle.origin);
        std::thread::sleep(Duration::from_millis(50));
        all &= go(&row.display, *to);
    }
    if let Ok(pointer) = pointer {
        let _ = CGDisplay::warp_mouse_cursor_position(pointer);
    }
    all
}

/// A switch is running. Repeats of a held key are dropped meanwhile, so that letting go
/// of Z stops on the desktop that is on the screen.
static BUSY: AtomicBool = AtomicBool::new(false);

pub fn busy() -> bool {
    BUSY.load(Ordering::SeqCst)
}

/// Go to the next desktop with a window, or the previous one for `dir` -1, and focus its
/// first or last window. False, and nothing happens, where there is no other.
pub fn step(dir: i32) -> bool {
    let windows = crate::output::window_ids_on_all_desktops();
    let rows = rows();
    let steps = steps(&rows, dir, |space| {
        windows_on(space).iter().any(|id| windows.contains(id))
    });
    if steps.is_empty() {
        return false;
    }
    if BUSY.swap(true, Ordering::SeqCst) {
        return true;
    }
    std::thread::spawn(move || {
        let mut rows = rows;
        // Clx cannot focus every window (one without a title), and then this goes one further. In the
        // end that is the desktop where it began.
        let home: Vec<usize> = rows.iter().map(|row| row.current).collect();
        for to in steps.into_iter().chain([home]) {
            if !show(&rows, &to) || crate::output::focus_edge_window(dir) {
                break;
            }
            rows = self::rows();
        }
        BUSY.store(false, Ordering::SeqCst);
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(spaces: &[u64], current: usize) -> Row {
        let (display, spaces) = (String::new(), spaces.to_vec());
        Row {
            display,
            spaces,
            current,
        }
    }

    #[test]
    fn the_last_desktop_leads_to_the_first() {
        let rows = [row(&[1, 4, 5], 2)];
        assert_eq!(steps(&rows, 1, |_| true), [[0], [1]]);
        assert_eq!(steps(&rows, -1, |_| true), [[1], [0]]);
        let rows = [row(&[1, 4, 5], 0)];
        assert_eq!(steps(&rows, 1, |_| true), [[1], [2]]);
        assert_eq!(steps(&rows, -1, |_| true), [[2], [1]]);
    }

    #[test]
    fn empty_desktops_are_skipped() {
        let rows = [row(&[1, 4, 5], 0)];
        assert_eq!(steps(&rows, 1, |space| space != 4), [[2]]);
        assert!(steps(&rows, 1, |space| space == 1).is_empty());
        assert!(steps(&[row(&[1], 0)], 1, |_| true).is_empty());
        assert!(steps(&[], 1, |_| true).is_empty());
    }

    #[test]
    fn displays_switch_together() {
        // The second display has one desktop less and stays on its last.
        let rows = [row(&[1, 2, 3], 1), row(&[7, 8], 1)];
        assert_eq!(steps(&rows, 1, |_| true), [[2, 1], [0, 0]]);
        // Where only the display with more desktops is further on, it leads.
        let rows = [row(&[1], 0), row(&[7, 8, 9], 2)];
        assert_eq!(steps(&rows, 1, |_| true), [[0, 0], [0, 1]]);
    }
}
