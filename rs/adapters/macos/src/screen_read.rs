//! Reading the front window for the control socket: `? tree`, `? ocr` and `? capture`.
//!
//! What was found carries `text`, a frame, and where to click it, `cx` and `cy`, in the
//! points `m x y` takes. Whether the user allows it is checked before, in `capslockx_core::control`.

use crate::ax::{attribute, front_app, hurry, point_of, raw, size_of, text_of, window_id};
use capslockx_core::access::Access;
use capslockx_core::platform::{around, common, Area, Front, Scene};
use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use core_graphics::display::CGDisplay;
use core_graphics::geometry::CGRect;
use core_graphics::window::{
    copy_window_info, kCGNullWindowID, kCGWindowAlpha, kCGWindowBounds, kCGWindowLayer,
    kCGWindowListExcludeDesktopElements, kCGWindowListOptionOnScreenOnly, kCGWindowNumber,
    kCGWindowOwnerPID,
};
use objc2::MainThreadMarker;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::ffi::c_void;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const HELPER_BUDGET: Duration = Duration::from_secs(15);
const NO_HELPER: &str = "not_supported: this package of CapsLockX cannot take pictures or find \
                         texts in them: the clx-ocr helper is not beside clx";
/// How `clx-ocr` exits when there is no such window, and when it may not see the screen.
const NO_WINDOW: i32 = 2;
const NO_PERMISSION: i32 = 6;
const TREE_BUDGET: Duration = Duration::from_secs(2);
const MAX_ELEMENTS: usize = 5000;
const MAX_DEPTH: usize = 60;

extern "C" {
    fn CFHash(of: CFTypeRef) -> usize;
    fn AXUIElementCopyMultipleAttributeValues(
        element: *mut c_void,
        attributes: CFArrayRef,
        options: u32,
        values: *mut CFArrayRef,
    ) -> i32;
}

// ── ? capture and ? ocr ──────────────────────────────────────────────────────

/// The window that `? tree` reads, with the menus and lists that are open on it.
pub fn front() -> Result<Front, String> {
    match front_here() {
        Err(why) if why == OWN => {}
        seen => return seen,
    }
    let (done, seen) = channel();
    crate::permission::on_main(move |_| {
        let _ = done.send(front_here());
    });
    let busy = |_| Err("unclear: clx is busy, and does not tell about its window".into());
    seen.recv_timeout(HELPER_BUDGET).unwrap_or_else(busy)
}

fn front_here() -> Result<Front, String> {
    let (app, window) = front_window()?;
    let id = window_id(&window).ok_or("no_window: the front window is not on the screen")?;
    let windows = on_screen();
    let areas = parts(&windows, id).into_iter().map(|part| part.area);
    let area = areas.reduce(around);
    Ok(Front {
        id: id.into(),
        app: title_of(&app),
        title: title_of(&window),
        area: area.ok_or("no_window: the front window is not on the screen")?,
    })
}

/// The screen with most of the front window on it, or else the main one.
pub fn screen() -> Area {
    let front = front().map(|front| front.area);
    let shows = |screen: &Area| match front {
        Ok(front) => common(front, *screen).map_or(0, |(_, _, w, h)| i64::from(w) * i64::from(h)),
        Err(_) => 0,
    };
    let screens = CGDisplay::active_displays().unwrap_or_default();
    let screens = screens
        .into_iter()
        .map(|id| area_of(CGDisplay::new(id).bounds()));
    let most = screens.filter(|screen| shows(screen) > 0).max_by_key(shows);
    most.unwrap_or_else(|| area_of(CGDisplay::main().bounds()))
}

fn area_of(rect: CGRect) -> Area {
    let whole = |n: f64| n.round() as i32;
    let (at, size) = (rect.origin, rect.size);
    (
        whole(at.x),
        whole(at.y),
        whole(size.width),
        whole(size.height),
    )
}

/// A window that is on the screen.
#[derive(Debug, Clone, PartialEq)]
struct Shown {
    id: u32,
    pid: i32,
    layer: i32,
    /// One can see something of it.
    visible: bool,
    area: Area,
}

/// From front to back.
fn on_screen() -> Vec<Shown> {
    let options = kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements;
    let Some(windows) = copy_window_info(options, kCGNullWindowID) else {
        return Vec::new();
    };
    let shown = windows.iter().filter_map(|window| {
        let window: CFDictionary<CFString, CFType> =
            unsafe { CFDictionary::wrap_under_get_rule(*window as _) };
        let number = |key| window.find(key)?.downcast::<CFNumber>();
        // SAFETY: the names of the entries are constants of the system.
        unsafe {
            let bounds = window.find(kCGWindowBounds)?.downcast::<CFDictionary>()?;
            Some(Shown {
                id: number(kCGWindowNumber)?.to_i64()? as u32,
                pid: number(kCGWindowOwnerPID)?.to_i32()?,
                layer: number(kCGWindowLayer)?.to_i32()?,
                visible: number(kCGWindowAlpha).and_then(|n| n.to_f64()) != Some(0.0),
                area: area_of(CGRect::from_dict_representation(&bounds)?),
            })
        }
    });
    shown.collect()
}

/// The program with the first window behind those of clx.
pub fn next_program() -> Option<i32> {
    let clx = std::process::id() as i32;
    let is_next = |it: &&Shown| it.pid != clx && it.layer == 0 && it.visible;
    on_screen().iter().find(is_next).map(|it| it.pid)
}

/// The window, and the menus, lists and dialogs of its program that lie on it, or beside one
/// of them. From front to back.
fn parts(windows: &[Shown], id: u32) -> Vec<&Shown> {
    /// Up to macOS 15 the icon in the menu bar is a window of its program.
    const MENU_BAR_ICON: i32 = 25;
    let Some(at) = windows.iter().position(|window| window.id == id) else {
        return Vec::new();
    };
    let window = &windows[at];
    let (mut parts, mut all) = (vec![window], window.area);
    // The orange frame is not part of a window of clx.
    let is_sign =
        |it: &Shown| it.layer == crate::sign::ON_TOP && it.pid == std::process::id() as i32;
    for other in windows[..at].iter().rev() {
        let (x, y, w, h) = other.area;
        // A menu that opens from another one can begin just beside it.
        let near = (x - 2, y - 2, w + 4, h + 4);
        let is_part = other.pid == window.pid
            && other.visible
            && other.layer != MENU_BAR_ICON
            && !is_sign(other);
        if is_part && common(near, all).is_some() {
            all = around(all, other.area);
            parts.insert(0, other);
        }
    }
    parts
}

/// The texts in a picture of `area`, and where they are.
pub fn texts(of: Scene, area: Area) -> Result<Value, String> {
    let answer = look("--texts", of, area)?;
    serde_json::from_str(&answer).map_err(|e| format!("clx-ocr answered something odd: {e}"))
}

/// A PNG in base64.
pub fn picture(of: Scene, area: Area) -> Result<String, String> {
    look("--picture", of, area)
}

/// What the `clx-ocr` helper says, which comes with clx.
fn look(how: &str, of: Scene, area: Area) -> Result<String, String> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    static PROMPTED: AtomicBool = AtomicBool::new(false);
    let mut command = helper().ok_or(NO_HELPER)?;
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    // Not before the turn came, because that can take long.
    crate::permission::unlocked()?;
    let what = match of {
        Scene::Screen => {
            let screens = CGDisplay::active_displays().unwrap_or_default();
            let on = |id| common(area_of(CGDisplay::new(id).bounds()), area).is_some();
            if !screens.into_iter().any(on) {
                return Err("not_found: that is on no screen".into());
            }
            crate::sign::hide();
            "screen".to_owned()
        }
        Scene::Window(front) => {
            let windows = on_screen();
            let parts = parts(&windows, front.id as u32).into_iter();
            parts
                .map(|part| part.id.to_string())
                .collect::<Vec<_>>()
                .join(",")
        }
    };
    if what.is_empty() {
        return Err("no_window: the window is gone".into());
    }
    let (x, y, w, h) = area;
    command.args([how, &what]);
    command.args([x, y, w, h].map(|n| n.to_string()));
    run(command, HELPER_BUDGET).map_err(|failure| match failure.code {
        // A script in a loop must not keep reopening the prompt.
        Some(NO_PERMISSION) if !PROMPTED.swap(true, Ordering::SeqCst) => {
            let next = crate::permission::request_screen_recording();
            format!("no_permission: clx has no Screen Recording permission: {next}")
        }
        Some(NO_PERMISSION) => format!("no_permission: {}", failure.why),
        Some(NO_WINDOW) => "no_window: the window is gone".into(),
        _ => failure.why,
    })
}

/// Whether clx may see the screen. Asks a fresh process, because a running one
/// keeps seeing the answer it started with.
pub fn may_capture() -> bool {
    match helper() {
        Some(mut command) => {
            command.arg("--check");
            run(command, Duration::from_secs(3)).is_ok()
        }
        None => crate::permission::may_capture_since_start(),
    }
}

/// Whether pictures can work here at all.
pub fn has_helper() -> Result<(), String> {
    helper().map(drop).ok_or(NO_HELPER.into())
}

fn helper() -> Option<Command> {
    let path = std::env::current_exe().ok()?.parent()?.join("clx-ocr");
    path.exists().then(|| Command::new(path))
}

struct Failure {
    code: Option<i32>,
    why: String,
}

impl From<String> for Failure {
    fn from(why: String) -> Self {
        Self { code: None, why }
    }
}

/// Stdout of `command`, which is killed once `budget` is spent.
fn run(mut command: Command, budget: Duration) -> Result<String, Failure> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start clx-ocr: {e}"))?;
    fn drain(pipe: Option<impl Read + Send + 'static>) -> std::thread::JoinHandle<String> {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            String::from_utf8_lossy(&bytes).into_owned()
        })
    }
    let (out, err) = (drain(child.stdout.take()), drain(child.stderr.take()));
    let deadline = Instant::now() + budget;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(5));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("no answer within {} s", budget.as_secs()).into());
            }
        }
    };
    let (out, err) = (
        out.join().unwrap_or_default(),
        err.join().unwrap_or_default(),
    );
    if status.success() {
        Ok(out)
    } else {
        Err(Failure {
            code: status.code(),
            why: err.trim().to_string(),
        })
    }
}

// ── ? tree ───────────────────────────────────────────────────────────────────

/// The system answers questions about clx on the thread that asks. Only the main one may touch
/// the windows, or WebKit ends the program. A look at a whole page takes too long there,
/// because the keys wait for that thread too.
const OWN: &str = "no_window: a window of CapsLockX itself is in front, and clx-do does not \
                   read those. Bring the window to the front that you want to use";

/// The application in front, and its window that has the focus.
fn front_window() -> Result<(CFType, CFType), String> {
    // Without the grant these calls can hang in the kernel, beyond any kill.
    crate::permission::able(Access::Read)?;
    let app = front_app().ok_or("no_window: no application is in front")?;
    let own = crate::ax::pid(&app) == Some(std::process::id() as i32);
    if own && MainThreadMarker::new().is_none() {
        return Err(OWN.into());
    }
    let window = ["AXFocusedWindow", "AXMainWindow"]
        .iter()
        .find_map(|name| attribute(&app, name));
    match window {
        Some(window) => Ok((app, window)),
        None => Err(without_a_window(&app)),
    }
}

/// Why nothing can be said about the window of the application in front.
fn without_a_window(app: &CFType) -> String {
    let pid = crate::ax::pid(app);
    let has_one = |it: &Shown| Some(it.pid) == pid && it.layer == 0 && it.visible;
    match on_screen().iter().any(has_one) {
        true => "unclear: the application in front does not tell about its window; it may be busy",
        false => "no_window: the application in front has no window",
    }
    .to_owned()
}

fn title_of(element: &CFType) -> String {
    attribute(element, "AXTitle").map_or_else(String::new, |title| text_of(&title))
}

/// Controls and texts of the front window, as accessibility reports them.
pub fn tree() -> Result<String, String> {
    let (app, window) = front_window()?;
    let mut walk = Walk {
        items: Vec::new(),
        seen: 0,
        deadline: Instant::now() + TREE_BUDGET,
        truncated: false,
    };
    known().forget_old();
    walk.visit(&window, 0, None);
    Ok(json!({
        "app": title_of(&app),
        "window": title_of(&window),
        "truncated": walk.truncated,
        // The items say `value`, `sort`, `enabled`, `focused`, `label` where it matters.
        "states": true,
        "items": walk.items,
    })
    .to_string())
}

/// Numbers for elements, so that the next look can tell which one is which. Only
/// comparing them says so for sure: a hash can be shared.
#[derive(Default)]
struct Known {
    by_hash: HashMap<usize, Vec<Numbered>>,
    last: u64,
}

struct Numbered {
    element: CFType,
    number: u64,
    seen: Instant,
}

// Accessibility elements are immutable names for something in another process.
unsafe impl Send for Known {}

/// An element that no look has seen for so long gets a new number.
const FORGET: Duration = Duration::from_secs(60);

fn known() -> MutexGuard<'static, Known> {
    static KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(Mutex::default);
    KNOWN.lock().unwrap_or_else(|e| e.into_inner())
}

impl Known {
    fn number(&mut self, element: &CFType) -> u64 {
        let hash = unsafe { CFHash(element.as_CFTypeRef()) };
        let alike = self.by_hash.entry(hash).or_default();
        if let Some(it) = alike.iter_mut().find(|it| it.element == *element) {
            it.seen = Instant::now();
            return it.number;
        }
        self.last += 1;
        alike.push(Numbered {
            element: element.clone(),
            number: self.last,
            seen: Instant::now(),
        });
        self.last
    }

    fn forget_old(&mut self) {
        self.by_hash.retain(|_, alike| {
            alike.retain(|it| it.seen.elapsed() < FORGET);
            !alike.is_empty()
        });
    }
}

type Frame = (f64, f64, f64, f64);

/// kAXErrorInvalidUIElement: it went away during the walk.
const GONE: i32 = -25202;

struct Walk {
    items: Vec<Value>,
    seen: usize,
    deadline: Instant,
    truncated: bool,
}

impl Walk {
    /// `visible`: the part of the window that shows it. What is scrolled out of
    /// that cannot be clicked, something else is there.
    fn visit(&mut self, element: &CFType, depth: usize, visible: Option<Frame>) {
        if self.seen >= MAX_ELEMENTS || depth > MAX_DEPTH || Instant::now() > self.deadline {
            self.truncated = true;
            return;
        }
        self.seen += 1;
        let names = [
            "AXRole",
            "AXSubrole",
            "AXTitle",
            "AXDescription",
            "AXValue",
            "AXPosition",
            "AXSize",
            "AXChildren",
            "AXEnabled",
            "AXSortDirection",
            "AXFocused",
            "AXPlaceholderValue",
        ]
        .map(CFString::new);
        let names = CFArray::from_CFTypes(&names);
        let mut values: CFArrayRef = std::ptr::null();
        hurry(element);
        let rc = unsafe {
            AXUIElementCopyMultipleAttributeValues(
                raw(element),
                names.as_concrete_TypeRef(),
                0,
                &mut values,
            )
        };
        if values.is_null() {
            // An app that is too busy to answer has not said that nothing is there.
            self.truncated |= rc != GONE || depth == 0;
            return;
        }
        let values: CFArray<CFType> = unsafe { CFArray::wrap_under_create_rule(values) };
        if rc != 0 || values.len() != names.len() {
            self.truncated |= rc != GONE || depth == 0;
            return;
        }
        let value = |i: isize| values.get(i).map(|v| (*v).clone());
        let text = |i: isize| value(i).map(|v| text_of(&v)).unwrap_or_default();

        let mut role = text(0);
        let secret = is_secret(&role, &text(1));
        let frame = value(5)
            .and_then(|v| point_of(&v))
            .zip(value(6).and_then(|v| size_of(&v)))
            .map(|((x, y), (w, h))| (x, y, w, h));
        let within = match frame {
            Some(frame) if depth == 0 || role == "AXScrollArea" => Some(overlap(frame, visible)),
            _ => visible,
        };
        let mut label = [2, 3, 4]
            .into_iter()
            .filter(|i| !(secret && *i == 4))
            .map(text)
            .find(|t| !t.trim().is_empty())
            .unwrap_or_default();
        // As on Windows, so that `click all button "Close"` leaves the window alone.
        if let Some(name) = window_button(&text(1)).filter(|_| depth == 1) {
            role = "AXWindowButton".into();
            label = name.into();
        }
        if let Some(frame) = frame {
            let is_there = || reachable(clicked(&role, frame), visible);
            if depth > 0 && worth_listing(&role, &label) && is_there() {
                let mut item = item(&role, &label, frame, depth);
                // The same thing has the same one in the next look.
                item["id"] = known().number(element).to_string().into();
                if is_input(&role) {
                    // `text` can be what is in the field, so say what it is for.
                    let title = || attribute(element, "AXTitleUIElement");
                    let title = || title().map(|t| label_of(&t)).unwrap_or_default();
                    let said = |t: &String| !t.trim().is_empty();
                    let label = [2, 3].into_iter().map(text).find(said);
                    let label = label.or_else(|| Some(title()).filter(said));
                    item["label"] = label.unwrap_or_else(|| text(11)).into();
                }
                if secret {
                    item["secret"] = true.into();
                }
                if value(10).and_then(|v| v.downcast::<CFBoolean>()) == Some(true.into()) {
                    item["focused"] = true.into();
                }
                // A password must not get out here either.
                if !secret {
                    let shown = value(4).map(|v| state_of(&v)).unwrap_or_default();
                    if !shown.is_empty() && (shown != label || is_input(&role)) {
                        item["value"] = shown.into();
                    }
                }
                if value(8).and_then(|v| v.downcast::<CFBoolean>()) == Some(false.into()) {
                    item["enabled"] = false.into();
                }
                if let Some(sort) = sort_of(&text(9)) {
                    item["sort"] = sort.into();
                }
                self.items.push(item);
            }
        }
        if secret {
            return;
        }
        if let Some(children) = value(7).and_then(|v| v.downcast::<CFArray>()) {
            for child in children.iter() {
                let child = unsafe { CFType::wrap_under_get_rule(*child as CFTypeRef) };
                self.visit(&child, depth + 1, within);
                if self.truncated {
                    return;
                }
            }
        }
    }
}

/// What the button does with the window. The system has no name for it.
fn window_button(subrole: &str) -> Option<&'static str> {
    match subrole {
        "AXCloseButton" => Some("Close"),
        "AXMinimizeButton" => Some("Minimize"),
        "AXZoomButton" | "AXFullScreenButton" => Some("Maximize"),
        _ => None,
    }
}

fn is_input(role: &str) -> bool {
    matches!(
        role,
        "AXTextField" | "AXTextArea" | "AXComboBox" | "AXSecureTextField"
    )
}

/// What a text next to a field says.
fn label_of(element: &CFType) -> String {
    ["AXValue", "AXTitle"]
        .iter()
        .filter_map(|name| attribute(element, name))
        .map(|text| text_of(&text))
        .find(|text| !text.trim().is_empty())
        .unwrap_or_default()
}

/// A text, or the number behind a switch or a slider: 0 is off, 1 is on.
fn state_of(value: &CFType) -> String {
    if let Some(number) = value.downcast::<CFNumber>() {
        return number.to_f64().map(|n| n.to_string()).unwrap_or_default();
    }
    match value.downcast::<CFBoolean>() {
        Some(yes) => u8::from(bool::from(yes)).to_string(),
        None => text_of(value),
    }
}

fn sort_of(direction: &str) -> Option<&'static str> {
    match direction {
        "AXAscendingSortDirection" => Some("ascending"),
        "AXDescendingSortDirection" => Some("descending"),
        _ => None,
    }
}

/// Password fields are listed, never what is in them.
fn is_secret(role: &str, subrole: &str) -> bool {
    role == "AXSecureTextField" || subrole == "AXSecureTextField"
}

/// Everything that says something, and controls even when they do not.
fn worth_listing(role: &str, label: &str) -> bool {
    !label.is_empty()
        || matches!(
            role,
            "AXButton"
                | "AXCheckBox"
                | "AXComboBox"
                | "AXLink"
                | "AXMenuButton"
                | "AXPopUpButton"
                | "AXRadioButton"
                | "AXSlider"
                | "AXTextArea"
                | "AXTextField"
        )
}

/// What of `frame` can be seen within `visible`.
fn overlap((x, y, w, h): Frame, visible: Option<Frame>) -> Frame {
    let Some((vx, vy, vw, vh)) = visible else {
        return (x, y, w, h);
    };
    let (left, top) = (x.max(vx), y.max(vy));
    let (right, bottom) = ((x + w).min(vx + vw), (y + h).min(vy + vh));
    (left, top, right - left, bottom - top)
}

fn reachable((x, y, w, h): Frame, window: Option<Frame>) -> bool {
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    w > 0.0
        && h > 0.0
        && window.is_none_or(|(wx, wy, ww, wh)| {
            (wx..=wx + ww).contains(&cx) && (wy..=wy + wh).contains(&cy)
        })
}

/// The part of it that a click has to hit.
fn clicked(role: &str, frame: Frame) -> Frame {
    clx_ipc::clicked_part(short(role), frame.into()).into()
}

/// The name of a role as scripts know it.
fn short(role: &str) -> &str {
    role.strip_prefix("AX").unwrap_or(role)
}

/// `cx` and `cy` are where a click on it goes.
fn item(role: &str, text: &str, frame: Frame, depth: usize) -> Value {
    let whole = |n: f64| n.round() as i64;
    let (x, y, w, h) = frame;
    let (left, top, wide, high) = clicked(role, frame);
    json!({
        "role": short(role),
        "text": text,
        "x": whole(x), "y": whole(y), "w": whole(w), "h": whole(h),
        "cx": whole(left + wide / 2.0), "cy": whole(top + high / 2.0),
        "depth": depth,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_fields_are_secret() {
        assert!(is_secret("AXTextField", "AXSecureTextField"));
        assert!(!is_secret("AXTextField", "AXSearchField"));
    }

    #[test]
    fn lists_what_can_be_read_or_clicked() {
        assert!(worth_listing("AXStaticText", "water bottle"));
        assert!(worth_listing("AXButton", ""));
        assert!(!worth_listing("AXGroup", ""));
        let window = Some((100.0, 100.0, 400.0, 300.0));
        assert!(reachable((110.0, 110.0, 50.0, 20.0), window));
        assert!(!reachable((110.0, 900.0, 50.0, 20.0), window));
        assert!(!reachable((110.0, 110.0, 0.0, 20.0), window));
        // A list in it that is scrolled: its third row lies under what follows it.
        let list = overlap((100.0, 120.0, 400.0, 60.0), window);
        assert!(reachable((100.0, 150.0, 400.0, 20.0), Some(list)));
        assert!(!reachable((100.0, 190.0, 400.0, 20.0), Some(list)));
        let below = overlap((100.0, 500.0, 400.0, 60.0), window);
        assert!(!reachable((100.0, 510.0, 400.0, 20.0), Some(below)));
    }

    #[test]
    fn a_menu_belongs_to_the_window_that_it_lies_on() {
        let shown = |id, pid, layer, area| Shown {
            id,
            pid,
            layer,
            visible: true,
            area,
        };
        // From front to back.
        let mut windows = vec![
            shown(1, 5, 25, (110, 100, 20, 20)),  // its icon in the menu bar
            shown(2, 5, 101, (330, 210, 80, 90)), // a menu that opened from the next one
            shown(3, 5, 101, (250, 200, 80, 90)),
            shown(4, 9, 101, (120, 120, 50, 50)), // of another program
            shown(5, 5, 3, (900, 900, 50, 50)),   // a palette far away
            shown(6, 5, 0, (100, 100, 200, 200)),
            shown(7, 5, 0, (120, 120, 500, 500)), // another window behind it
        ];
        let ids = |windows: &[Shown], id| {
            let parts = parts(windows, id).into_iter();
            parts.map(|part| part.id).collect::<Vec<_>>()
        };
        assert_eq!(ids(&windows, 6), [2, 3, 6]);
        assert_eq!(ids(&windows, 8), [0; 0]);
        windows[2].visible = false;
        assert_eq!(ids(&windows, 6), [6]);
        // The orange frame around a window of clx itself.
        let me = std::process::id() as i32;
        let sign = crate::sign::ON_TOP;
        let of_clx = [
            shown(1, me, sign, (100, 100, 200, 200)),
            shown(2, me, 101, (120, 120, 50, 50)),
            shown(3, me, 0, (100, 100, 200, 200)),
        ];
        assert_eq!(ids(&of_clx, 3), [2, 3]);
    }

    #[test]
    fn the_same_thing_keeps_its_number() {
        let text = |t: &str| CFString::new(t).as_CFType();
        let mut known = Known::default();
        let tea = known.number(&text("tea"));
        assert_ne!(known.number(&text("water")), tea);
        known.forget_old();
        assert_eq!(known.number(&text("tea")), tea);
    }

    #[test]
    fn states_become_texts() {
        assert_eq!(state_of(&CFNumber::from(1).as_CFType()), "1");
        assert_eq!(state_of(&CFNumber::from(0.5).as_CFType()), "0.5");
        assert_eq!(state_of(&CFBoolean::from(false).as_CFType()), "0");
        assert_eq!(state_of(&CFString::new("water").as_CFType()), "water");
        assert_eq!(sort_of("AXAscendingSortDirection"), Some("ascending"));
        assert_eq!(sort_of("AXUnknownSortDirection"), None);
    }

    #[test]
    fn items_carry_a_centre_to_click() {
        let v = item("AXButton", "OK", (10.0, 20.0, 31.0, 10.0), 3);
        assert_eq!(v["role"], "Button");
        assert_eq!((&v["cx"], &v["cy"]), (&json!(26), &json!(25)));
    }

    #[test]
    fn a_stuck_helper_is_killed() {
        let mut sleep = Command::new("/bin/sleep");
        sleep.arg("20");
        let start = Instant::now();
        assert!(run(sleep, Duration::from_millis(50)).is_err());
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    /// For trying `clx-do` by hand against this code while another clx runs:
    /// `CLX_DO_READ_IN_TEST=1 CLX_IPC=/tmp/x/s cargo test … serve_for_a_while -- --ignored`
    #[test]
    #[ignore = "opens a control socket that clicks and types"]
    fn serve_for_a_while() {
        assert!(std::env::var_os("CLX_IPC").is_some(), "set CLX_IPC");
        assert!(crate::permission::may_control(), "no Accessibility");
        capslockx_core::control::start(std::sync::Arc::new(crate::output::MacPlatform));
        std::thread::sleep(Duration::from_secs(600));
    }
}
