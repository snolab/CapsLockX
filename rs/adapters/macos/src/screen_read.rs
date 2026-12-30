//! Reading the front window for the control socket: `? tree` and `? ocr`.
//!
//! Both answer one line of JSON whose `items` carry `text`, a frame and its
//! centre `cx`, `cy` in the points `m x y` takes. Whether the user allows it is checked
//! before, in `capslockx_core::control`.

use crate::ax::{attribute, front_app, hurry, point_of, raw, size_of, text_of};
use capslockx_core::access::Access;
use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::ffi::c_void;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const OCR_BUDGET: Duration = Duration::from_secs(15);
const NO_HELPER: &str = "not_supported: this package of CapsLockX has no text recognition: the \
                         clx-ocr helper is not beside clx";
/// How `clx-ocr` exits when there is no window, and when it may not capture.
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

// ── ? ocr ────────────────────────────────────────────────────────────────────

/// Text in the front window, or in `region` (x, y, width, height), found by the
/// `clx-ocr` helper that ships next to clx.
pub fn ocr(region: Option<(i32, i32, i32, i32)>) -> Result<String, String> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    static PROMPTED: AtomicBool = AtomicBool::new(false);
    let mut command = helper().ok_or(NO_HELPER)?;
    command.arg("--json");
    if let Some((x, y, w, h)) = region {
        command.args([x, y, w, h].map(|n| n.to_string()));
    }
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    // Not before the turn came, because that can take long.
    crate::permission::unlocked()?;
    let answer = run(command, OCR_BUDGET).map_err(|failure| match failure.code {
        // A script in a loop must not keep reopening the prompt.
        Some(NO_PERMISSION) if !PROMPTED.swap(true, Ordering::SeqCst) => {
            let next = crate::permission::request_screen_recording();
            format!("no_permission: clx has no Screen Recording permission: {next}")
        }
        Some(NO_PERMISSION) => format!("no_permission: {}", failure.why),
        Some(NO_WINDOW) => "no_window: no window is in front".into(),
        _ => failure.why,
    })?;
    serde_json::from_str::<Value>(&answer)
        .map(|json| json.to_string())
        .map_err(|e| format!("clx-ocr answered something odd: {e}"))
}

/// Whether `? ocr` may capture. Asks a fresh process, because a running one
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

/// Whether `? ocr` can work here at all.
pub fn has_ocr() -> Result<(), String> {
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

/// Controls and texts of the front window, as accessibility reports them.
pub fn tree() -> Result<String, String> {
    // Without the grant these calls can hang in the kernel, beyond any kill.
    crate::permission::able(Access::Read)?;
    let app = front_app().ok_or("no_window: no application is in front")?;
    let window = ["AXFocusedWindow", "AXMainWindow"]
        .iter()
        .find_map(|name| attribute(&app, name))
        .ok_or("no_window: the front application has no window accessibility can see")?;

    let mut walk = Walk {
        items: Vec::new(),
        seen: 0,
        deadline: Instant::now() + TREE_BUDGET,
        truncated: false,
    };
    known().forget_old();
    walk.visit(&window, 0, None);
    Ok(json!({
        "app": attribute(&app, "AXTitle").map(|v| text_of(&v)).unwrap_or_default(),
        "window": attribute(&window, "AXTitle").map(|v| text_of(&v)).unwrap_or_default(),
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

        let role = text(0);
        let secret = is_secret(&role, &text(1));
        let frame = value(5)
            .and_then(|v| point_of(&v))
            .zip(value(6).and_then(|v| size_of(&v)))
            .map(|((x, y), (w, h))| (x, y, w, h));
        let within = match frame {
            Some(frame) if depth == 0 || role == "AXScrollArea" => Some(overlap(frame, visible)),
            _ => visible,
        };
        let label = [2, 3, 4]
            .into_iter()
            .filter(|i| !(secret && *i == 4))
            .map(text)
            .find(|t| !t.trim().is_empty())
            .unwrap_or_default();
        if let Some(frame) = frame {
            if depth > 0 && worth_listing(&role, &label) && reachable(frame, visible) {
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

fn item(role: &str, text: &str, (x, y, w, h): Frame, depth: usize) -> Value {
    let whole = |n: f64| n.round() as i64;
    json!({
        "role": role.strip_prefix("AX").unwrap_or(role),
        "text": text,
        "x": whole(x), "y": whole(y), "w": whole(w), "h": whole(h),
        "cx": whole(x + w / 2.0), "cy": whole(y + h / 2.0),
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
