//! Desktops (Spaces). After the last window of a desktop Space+Z goes on with the next
//! one, Space+number shows a desktop, and Space+Shift+number takes the window in use along.
//!
//! macOS has no public API for desktops, and the private calls that set one confuse the
//! Dock. So this only *reads* them through SkyLight, and does the rest as a user does:
//! it switches with the system shortcuts, adds a desktop with the "+" of Mission Control,
//! and lets the Dock take a window along, as when it is dragged. One worker thread does it,
//! because that takes time and the keyboard hook must not wait.

use crate::ax;
use crate::output::{self, MacPlatform};
use core_foundation::array::CFArray;
use core_foundation::base::{CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use core_graphics::display::CGDisplay;
use core_graphics::event::{CGEvent, CGEventFlags};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::geometry::CGPoint;
use std::ffi::{c_void, CStr};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

const KEY_LEFT: u16 = 123;
const KEY_RIGHT: u16 = 124;
const KEY_ESCAPE: u16 = 53;
/// How long one switch may take. Usually it is 0.3 to 1 s, but a busy Mac needs longer.
const SWITCH_TIMEOUT: Duration = Duration::from_millis(3000);
/// How long Mission Control may take to open, to add a desktop, or to close.
const MISSION_CONTROL_TIMEOUT: Duration = Duration::from_millis(4000);

type Dict = CFDictionary<CFString, CFType>;

const SKYLIGHT: &CStr = c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight";
const DOCK: &CStr = c"/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices";

fn symbol(library: &CStr, name: &CStr) -> Option<*mut c_void> {
    unsafe {
        let lib = libc::dlopen(library.as_ptr(), libc::RTLD_LAZY);
        if lib.is_null() {
            return None;
        }
        let symbol = libc::dlsym(lib, name.as_ptr());
        (!symbol.is_null()).then_some(symbol)
    }
}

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
        let connection: extern "C" fn() -> i32 =
            std::mem::transmute(symbol(SKYLIGHT, c"SLSMainConnectionID")?);
        Some(Sky {
            connection: connection(),
            display_spaces: std::mem::transmute(symbol(SKYLIGHT, c"SLSCopyManagedDisplaySpaces")?),
            windows_of_spaces: std::mem::transmute(symbol(
                SKYLIGHT,
                c"SLSCopyWindowsWithOptionsAndTags",
            )?),
        })
    })
    .as_ref()
}

/// The keyboard shortcuts of the system, by their number.
struct Shortcuts {
    keys: extern "C" fn(id: i32, character: *mut u16, key: *mut u16, flags: *mut u64) -> i32,
    is_on: extern "C" fn(id: i32) -> bool,
    turn: extern "C" fn(id: i32, on: bool) -> i32,
}

fn shortcuts() -> Option<&'static Shortcuts> {
    static SHORTCUTS: OnceLock<Option<Shortcuts>> = OnceLock::new();
    SHORTCUTS
        .get_or_init(|| unsafe {
            Some(Shortcuts {
                keys: std::mem::transmute(symbol(SKYLIGHT, c"SLSGetSymbolicHotKeyValue")?),
                is_on: std::mem::transmute(symbol(SKYLIGHT, c"SLSIsSymbolicHotKeyEnabled")?),
                turn: std::mem::transmute(symbol(SKYLIGHT, c"SLSSetSymbolicHotKeyEnabled")?),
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
    /// Where in `spaces` "Desktop 1", "Desktop 2" and so on are. A full-screen app has
    /// no number.
    numbered: Vec<usize>,
    current: usize,
}

fn rows() -> Vec<Row> {
    let Some(sky) = sky() else { return Vec::new() };
    let raw = (sky.display_spaces)(sky.connection);
    if raw.is_null() {
        return Vec::new();
    }
    let number = |space: &Dict, key: &str| {
        let number = space.find(CFString::new(key))?;
        number.downcast::<CFNumber>()?.to_i64()
    };
    // The values are plain CFTypes, and only the system says what they are.
    let dict = |raw: *const c_void| -> Dict { unsafe { Dict::wrap_under_get_rule(raw as _) } };
    let displays: CFArray<Dict> = unsafe { CFArray::wrap_under_create_rule(raw as _) };
    let row = |display: &Dict| {
        const FULL_SCREEN: i64 = 4;
        let name = display.find(CFString::new("Display Identifier"))?;
        let current = dict(display.find(CFString::new("Current Space"))?.as_CFTypeRef());
        let current = number(&current, "id64")?;
        let list = display
            .find(CFString::new("Spaces"))?
            .downcast::<CFArray>()?;
        let list = list.iter().map(|space| dict(*space));
        let spaces: Vec<(i64, bool)> = list
            .filter_map(|space| {
                let has_number = number(&space, "type") != Some(FULL_SCREEN);
                Some((number(&space, "id64")?, has_number))
            })
            .collect();
        Some(Row {
            display: name.downcast::<CFString>()?.to_string(),
            current: spaces.iter().position(|(id, _)| *id == current)?,
            numbered: (0..spaces.len()).filter(|at| spaces[*at].1).collect(),
            spaces: spaces.iter().map(|(id, _)| *id as u64).collect(),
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

/// What each display shows for desktop number `n`: its own one with that number, or its
/// last, as in `steps`. None where no display has that many.
fn numbered(rows: &[Row], n: usize) -> Option<Vec<usize>> {
    let at = n.checked_sub(1)?;
    rows.iter().find(|row| at < row.numbered.len())?;
    let to = |row: &Row| {
        *row.numbered
            .get(at)
            .or(row.numbered.last())
            .unwrap_or(&row.current)
    };
    Some(rows.iter().map(to).collect())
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

/// The same for every desktop.
pub fn windows() -> Vec<u32> {
    let rows = rows();
    let spaces = rows.iter().flat_map(|row| &row.spaces);
    spaces.flat_map(|space| windows_on(*space)).collect()
}

fn wait(limit: Duration, done: impl Fn() -> bool) -> bool {
    let begin = Instant::now();
    while !done() {
        if begin.elapsed() > limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    true
}

/// Press "Switch to Desktop 1" or a later one, `at` counts from 0. It goes there in 0.3 s,
/// and Ctrl+←/→ takes 1 s for each desktop on the way (macOS 27). Most people have not
/// turned it on, so it is on for this one press. Their settings do not change.
fn jump(at: usize, done: impl Fn() -> bool) -> bool {
    const SWITCH_TO_DESKTOP_1: i32 = 118;
    const LAST: usize = 15;
    let Some(shortcuts) = shortcuts().filter(|_| at <= LAST) else {
        return false;
    };
    let id = SWITCH_TO_DESKTOP_1 + at as i32;
    let (mut character, mut key, mut flags) = (0, u16::MAX, 0);
    let rc = (shortcuts.keys)(id, &mut character, &mut key, &mut flags);
    if rc != 0 || key == u16::MAX {
        return false;
    }
    let on = (shortcuts.is_on)(id);
    if !on {
        (shortcuts.turn)(id, true);
        // The program in front would get the keys.
        if !(shortcuts.is_on)(id) {
            return false;
        }
    }
    MacPlatform::tap_with_flags(key, CGEventFlags::from_bits_truncate(flags));
    let there = wait(SWITCH_TIMEOUT, done);
    if !on {
        (shortcuts.turn)(id, false);
    }
    there
}

/// Make `display` show this desktop. Not "the third one", because that changes when an app
/// goes to full screen or comes back.
fn go(display: &str, space: u64) -> bool {
    let row = || rows().into_iter().find(|row| row.display == display);
    let is_there = || row().is_some_and(|row| row.spaces[row.current] == space);
    if is_there() {
        return true;
    }
    // With several displays the numbers go on from one display to the next. That is not
    // tried yet, so there only the arrows are used.
    if let [only] = &rows()[..] {
        let number = only
            .numbered
            .iter()
            .position(|at| only.spaces[*at] == space);
        if number.is_some_and(|number| jump(number, is_there)) {
            return true;
        }
    }
    for _ in 0..32 {
        let Some(from) = row() else { return false };
        let Some(to) = from.spaces.iter().position(|id| *id == space) else {
            return false;
        };
        if from.current == to {
            return true;
        }
        let key = if to > from.current {
            KEY_RIGHT
        } else {
            KEY_LEFT
        };
        // An arrow key carries the last two flags on a real keyboard as well.
        let flags = CGEventFlags::CGEventFlagControl
            | CGEventFlags::CGEventFlagSecondaryFn
            | CGEventFlags::CGEventFlagNumericPad;
        let shown = |row: &Row| row.spaces[row.current];
        let moved = || row().is_none_or(|now| shown(&now) != shown(&from));
        MacPlatform::tap_with_flags(key, flags);
        if !wait(SWITCH_TIMEOUT, moved) {
            eprintln!("[spaces] Ctrl+arrow did not switch the desktop. Is \"Move left/right a space\" on in the keyboard settings?");
            return false;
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
        return go(&row.display, row.spaces[to[0]]);
    }
    let pointer = pointer();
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
        all &= go(&row.display, row.spaces[*to]);
    }
    if let Some(pointer) = pointer {
        let _ = CGDisplay::warp_mouse_cursor_position(pointer);
    }
    all
}

/// Add desktops with the "+" of Mission Control until a display has `n`.
fn create(n: usize) {
    if !crate::permission::may_control() {
        return;
    }
    let counts = || -> Vec<usize> { rows().iter().map(|row| row.numbered.len()).collect() };
    // Mission Control belongs to WindowManager on macOS 27, and to the Dock before.
    let apps = Command::new("/usr/bin/pgrep")
        .args(["-x", "WindowManager|Dock"])
        .output();
    let apps = apps.map(|out| String::from_utf8_lossy(&out.stdout).into_owned());
    let apps: Vec<CFType> = apps
        .unwrap_or_default()
        .lines()
        .filter_map(|pid| ax::app(pid.trim().parse().ok()?))
        .collect();
    let part = |id, depth| {
        apps.iter()
            .find_map(|app| ax::find(app, "AXIdentifier", id, depth))
    };
    let is_open = || part("mc.display", 1).is_some();
    // By its place for a macOS that has another name for it.
    let button = || {
        part("mc.spaces.add", 4)
            .or_else(|| ax::find(&part("mc.spaces", 3)?, "AXRole", "AXButton", 0))
    };
    // Where it is open already this would close it.
    if !is_open() {
        let _ = Command::new("/usr/bin/open")
            .args(["-a", "Mission Control"])
            .status();
    }
    if !wait(MISSION_CONTROL_TIMEOUT, || button().is_some()) {
        eprintln!("[spaces] found no button for a new desktop in Mission Control");
    }
    while let Some(button) = button() {
        let before = counts();
        if before.iter().any(|count| *count >= n) {
            break;
        }
        // On a busy Mac the answer can come too late although the desktop is added.
        ax::press(&button);
        if !wait(MISSION_CONTROL_TIMEOUT, || counts() != before) {
            eprintln!("[spaces] Mission Control added no desktop");
            break;
        }
    }
    // Back to where we were. Unlike the shortcut of Mission Control this never opens it. If
    // the user has closed it already, the app in front would get the key.
    if is_open() {
        MacPlatform::tap_with_flags(KEY_ESCAPE, CGEventFlags::CGEventFlagNull);
        wait(MISSION_CONTROL_TIMEOUT, || !is_open());
    }
    // The windows are still on their way back to their places.
    std::thread::sleep(Duration::from_millis(400));
}

/// The displays, and what each shows for desktop number `n`. It is added if there is none.
fn desktop(n: usize) -> Option<(Vec<Row>, Vec<usize>)> {
    let rows = rows();
    if rows.is_empty() {
        eprintln!("[spaces] cannot read the desktops");
        return None;
    }
    if let Some(to) = numbered(&rows, n) {
        return Some((rows, to));
    }
    create(n);
    let rows = self::rows();
    let to = numbered(&rows, n)?;
    Some((rows, to))
}

fn pointer() -> Option<CGPoint> {
    let source = CGEventSource::new(CGEventSourceStateID::CombinedSessionState);
    let event = source.and_then(CGEvent::new).ok()?;
    Some(event.location())
}

/// Tell the Dock that a window is being dragged, or no longer.
fn drag(message: i32, window: u32) {
    type Send = extern "C" fn(message: i32, window: u32) -> i32;
    static SEND: OnceLock<Option<Send>> = OnceLock::new();
    let send = SEND.get_or_init(|| unsafe {
        let send = symbol(DOCK, c"CoreDockSendDragWindowMessage")?;
        Some(std::mem::transmute::<*mut c_void, Send>(send))
    });
    if let Some(send) = send {
        send(message, window);
    }
}

/// Until it is dropped the Dock takes this window along when the desktop changes. That needs
/// neither the pointer nor a title bar.
struct Carry(u32);

impl Carry {
    const BEGIN: i32 = 1;
    const END: i32 = 2;

    fn new(window: u32) -> Self {
        end_leftover_drag();
        drag(Self::BEGIN, window);
        std::thread::sleep(Duration::from_millis(40));
        Self(window)
    }
}

impl Drop for Carry {
    fn drop(&mut self) {
        drag(Self::END, self.0);
    }
}

/// Also for the start, because a clx that was killed cannot do it. While the Dock believes in
/// a drag, it ignores the swipes of the trackpad.
pub fn end_leftover_drag() {
    drag(Carry::END, 0);
}

/// The window in use, with its process. Not a sheet or a bubble that belongs to it, because
/// those are never the main window.
fn window() -> Option<(i32, u32)> {
    if !crate::permission::may_control() {
        return None;
    }
    let app = ax::front_app()?;
    let pid = ax::pid(&app)?;
    // Accessibility asks its own process right on this thread, and AppKit ends a program
    // that touches a window outside the main thread.
    if pid == std::process::id() as i32 {
        return None;
    }
    // If the system does not tell which app is in use, this is the one with the window on top,
    // and it can say no. A busy app that gives no answer in time is not a no.
    let in_use = ax::attribute(&app, "AXFrontmost").and_then(|it| it.downcast::<CFBoolean>());
    if in_use.is_some_and(|it| !bool::from(it)) {
        return None;
    }
    let window = ["AXMainWindow", "AXFocusedWindow"]
        .iter()
        .find_map(|name| ax::attribute(&app, name))?;
    Some((pid, ax::window_id(&window)?))
}

/// Take the window in use along to desktop number `n`.
fn take(n: usize) {
    let Some((rows, to)) = desktop(n) else { return };
    let (pid, window) = window().unwrap_or_default();
    let is_on = |space: u64| windows_on(space).contains(&window);
    let at = rows.iter().position(|row| is_on(row.spaces[row.current]));
    if let Some(at) = at {
        let (row, target) = (&rows[at], rows[at].spaces[to[at]]);
        // A full-screen app has a desktop to itself and stays there.
        if !is_on(target) && row.numbered.contains(&row.current) {
            // Only this display, so that the window does not go to another one.
            let mut first: Vec<usize> = rows.iter().map(|row| row.current).collect();
            first[at] = to[at];
            let carry = Carry::new(window);
            let came = show(&rows, &first) && wait(Duration::from_millis(400), || is_on(target));
            drop(carry);
            if came {
                output::focus_window(pid, window);
            } else {
                eprintln!("[spaces] the window did not come along");
            }
        }
    }
    show(&rows, &to);
}

#[derive(Debug, Clone, PartialEq)]
enum Job {
    /// Space+Z: the desktops that come next, best first, and which end of the row of
    /// windows to focus there.
    Step(Vec<Vec<usize>>, i32),
    Show(usize),
    /// The same with the window in use.
    Take(usize),
}

/// What there is to do. The first one is being done.
static JOBS: Mutex<Vec<Job>> = Mutex::new(Vec::new());

fn jobs() -> MutexGuard<'static, Vec<Job>> {
    JOBS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Of several desktops asked for in a row only the last one is shown.
fn add(jobs: &mut Vec<Job>, job: Job) {
    if jobs.last() == Some(&job) {
        return;
    }
    if let (Job::Show(_), [_, .., last @ Job::Show(_)]) = (&job, &mut jobs[..]) {
        *last = job;
        return;
    }
    jobs.push(job);
}

fn submit(job: Job) {
    let mut jobs = jobs();
    let idle = jobs.is_empty();
    add(&mut jobs, job);
    if idle {
        std::thread::spawn(work);
    }
}

fn work() {
    let mut next = jobs().first().cloned();
    while let Some(job) = next {
        // After a panic the keys must still work.
        if std::panic::catch_unwind(|| run(job)).is_err() {
            eprintln!("[spaces] a switch of the desktop failed");
        }
        let mut jobs = jobs();
        jobs.remove(0);
        next = jobs.first().cloned();
    }
}

fn run(job: Job) {
    match job {
        Job::Step(steps, dir) => {
            let mut rows = rows();
            // Clx cannot focus every window (one without a title), and then this goes one
            // further. In the end that is the desktop where it began.
            let home: Vec<usize> = rows.iter().map(|row| row.current).collect();
            for to in steps.into_iter().chain([home]) {
                if !show(&rows, &to) || output::focus_edge_window(dir) {
                    break;
                }
                rows = self::rows();
            }
        }
        Job::Show(n) => {
            if let Some((rows, to)) = desktop(n) {
                show(&rows, &to);
            }
            output::restart_cycle();
        }
        Job::Take(n) => {
            take(n);
            output::restart_cycle();
        }
    }
}

/// A desktop is being switched. Repeats of a held Z are dropped meanwhile, so that letting
/// go of it stops on the desktop that is on the screen.
pub fn busy() -> bool {
    !jobs().is_empty()
}

/// Go to the next desktop with a window, or the previous one for `dir` -1, and focus its
/// first or last window. False, and nothing happens, where there is no other.
pub fn step(dir: i32) -> bool {
    let windows = output::window_ids_on_all_desktops();
    let steps = steps(&rows(), dir, |space| {
        windows_on(space).iter().any(|id| windows.contains(id))
    });
    if steps.is_empty() {
        return false;
    }
    if !busy() {
        submit(Job::Step(steps, dir));
    }
    true
}

/// Show desktop number `n`. Returns at once.
pub fn show_number(n: usize) {
    submit(Job::Show(n));
}

/// Take the window in use along to desktop number `n`. Returns at once.
pub fn take_to_number(n: usize) {
    submit(Job::Take(n));
}

/// What `clx spaces` prints.
pub fn describe() -> String {
    let line = |row: &Row| {
        let number = row.numbered.iter().position(|at| *at == row.current);
        let current = match number {
            Some(number) => format!("desktop {}", number + 1),
            None => "a full-screen app".into(),
        };
        let (count, spaces) = (row.numbered.len(), &row.spaces);
        format!("{}: {current} of {count}, spaces {spaces:?}", row.display)
    };
    let lines: Vec<String> = rows().iter().map(line).collect();
    if lines.is_empty() {
        return "cannot read the desktops".into();
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(spaces: &[u64], current: usize) -> Row {
        Row {
            display: String::new(),
            spaces: spaces.to_vec(),
            numbered: (0..spaces.len()).collect(),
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

    #[test]
    fn a_full_screen_app_has_no_number() {
        let mut rows = [row(&[1, 9, 4, 5], 0)];
        rows[0].numbered.remove(1);
        assert_eq!(numbered(&rows, 1), Some(vec![0]));
        assert_eq!(numbered(&rows, 2), Some(vec![2]));
        assert_eq!(numbered(&rows, 3), Some(vec![3]));
        assert_eq!(numbered(&rows, 4), None);
        assert_eq!(numbered(&rows, 0), None);
        assert_eq!(numbered(&[], 1), None);
    }

    #[test]
    fn a_number_means_the_same_as_a_step() {
        // The second display has one desktop less and stays on its last.
        let rows = [row(&[1, 2, 3], 0), row(&[7, 8], 0)];
        assert_eq!(numbered(&rows, 2), Some(vec![1, 1]));
        assert_eq!(numbered(&rows, 3), Some(vec![2, 1]));
        assert_eq!(numbered(&rows, 4), None);
    }

    #[test]
    fn the_last_number_pressed_wins() {
        let mut jobs = Vec::new();
        for n in [2, 3, 4, 4] {
            add(&mut jobs, Job::Show(n));
        }
        assert_eq!(jobs, [Job::Show(2), Job::Show(4)]);
        // Back to the one that is just being shown.
        add(&mut jobs, Job::Show(2));
        assert_eq!(jobs, [Job::Show(2), Job::Show(2)]);
    }

    #[test]
    fn a_window_is_moved_whatever_comes_after_it() {
        let mut jobs = Vec::new();
        for job in [Job::Show(1), Job::Take(3), Job::Take(3), Job::Show(1)] {
            add(&mut jobs, job);
        }
        assert_eq!(jobs, [Job::Show(1), Job::Take(3), Job::Show(1)]);
    }
}
