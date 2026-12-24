//! Reading the front window for the control socket: `? tree` and `? ocr`.
//!
//! Both answer one line of JSON whose `items` carry `text`, a frame and its
//! centre `cx`, `cy` in the points `m x y` takes. Off unless the user turned it
//! on: whoever can reach the socket could otherwise read the screen with
//! permissions granted to clx.

use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::string::CFString;
use core_graphics::geometry::{CGPoint, CGSize};
use serde_json::{json, Value};
use std::ffi::c_void;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const OCR_BUDGET: Duration = Duration::from_secs(15);
/// How `clx-ocr` exits when it may not capture.
const NO_PERMISSION: i32 = 6;
const TREE_BUDGET: Duration = Duration::from_secs(2);
const MAX_ELEMENTS: usize = 5000;
const MAX_DEPTH: usize = 60;
const MAX_TEXT: usize = 200;

type AXUIElementRef = *mut c_void;
type CFStringRefRaw = *const c_void;

extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXUIElementCreateSystemWide() -> AXUIElementRef;
    fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
    fn AXUIElementSetMessagingTimeout(element: AXUIElementRef, seconds: f32) -> i32;
    fn AXUIElementCopyAttributeValue(
        element: AXUIElementRef,
        attribute: CFStringRefRaw,
        value: *mut *mut c_void,
    ) -> i32;
    fn AXUIElementCopyMultipleAttributeValues(
        element: AXUIElementRef,
        attributes: CFArrayRef,
        options: u32,
        values: *mut CFArrayRef,
    ) -> i32;
    fn AXValueGetTypeID() -> usize;
    fn AXValueGetValue(value: CFTypeRef, kind: u32, out: *mut c_void) -> bool;
}

fn allowed() -> Result<(), String> {
    if crate::config_store::clx_do_read() {
        return Ok(());
    }
    Err("reading the screen is off; turn on \"Let clx-do read the screen\" in CapsLockX preferences".into())
}

// ── ? ocr ────────────────────────────────────────────────────────────────────

/// Text in the front window, or in `region` (x, y, width, height), found by the
/// `clx-ocr` helper that ships next to clx.
pub fn ocr(region: Option<(i32, i32, i32, i32)>) -> Result<String, String> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    static PROMPTED: AtomicBool = AtomicBool::new(false);
    allowed()?;
    let mut command =
        helper().ok_or("the clx-ocr helper is missing from the folder clx runs from")?;
    command.arg("--json");
    if let Some((x, y, w, h)) = region {
        command.args([x, y, w, h].map(|n| n.to_string()));
    }
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let answer = run(command, OCR_BUDGET).map_err(|failure| {
        // A script in a loop must not keep reopening the prompt.
        if failure.code == Some(NO_PERMISSION) && !PROMPTED.swap(true, Ordering::SeqCst) {
            let next = crate::permission::request_screen_recording();
            return format!("no Screen Recording permission: {next}");
        }
        failure.why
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
    allowed()?;
    // Without the grant these calls can hang in the kernel, beyond any kill.
    if !unsafe { AXIsProcessTrusted() } {
        return Err("clx has no Accessibility permission".into());
    }
    let app = front_app().ok_or("no application is in front")?;
    let window = ["AXFocusedWindow", "AXMainWindow"]
        .iter()
        .find_map(|name| attribute(&app, name))
        .ok_or("the front application has no window accessibility can see")?;

    let mut walk = Walk {
        items: Vec::new(),
        seen: 0,
        deadline: Instant::now() + TREE_BUDGET,
        truncated: false,
        window: None,
    };
    walk.visit(&window, 0);
    Ok(json!({
        "app": attribute(&app, "AXTitle").map(|v| text_of(&v)).unwrap_or_default(),
        "window": attribute(&window, "AXTitle").map(|v| text_of(&v)).unwrap_or_default(),
        "truncated": walk.truncated,
        "items": walk.items,
    })
    .to_string())
}

fn front_app() -> Option<CFType> {
    let system = unsafe { owned(AXUIElementCreateSystemWide()) }?;
    attribute(&system, "AXFocusedApplication").or_else(|| {
        let pid = crate::output::frontmost_window_pid()?;
        unsafe { owned(AXUIElementCreateApplication(pid)) }
    })
}

unsafe fn owned(raw: *mut c_void) -> Option<CFType> {
    (!raw.is_null()).then(|| CFType::wrap_under_create_rule(raw as CFTypeRef))
}

fn raw(element: &CFType) -> AXUIElementRef {
    element.as_CFTypeRef() as AXUIElementRef
}

/// An app that has stopped answering must not hold the walk for long.
fn hurry(element: &CFType) {
    unsafe { AXUIElementSetMessagingTimeout(raw(element), 0.5) };
}

fn attribute(element: &CFType, name: &str) -> Option<CFType> {
    let name = CFString::new(name);
    let mut value: *mut c_void = std::ptr::null_mut();
    hurry(element);
    let rc = unsafe {
        AXUIElementCopyAttributeValue(
            raw(element),
            name.as_concrete_TypeRef() as CFStringRefRaw,
            &mut value,
        )
    };
    let value = unsafe { owned(value) };
    value.filter(|_| rc == 0)
}

fn text_of(value: &CFType) -> String {
    value
        .downcast::<CFString>()
        .map(|s| s.to_string().chars().take(MAX_TEXT).collect())
        .unwrap_or_default()
}

fn point_of(value: &CFType) -> Option<(f64, f64)> {
    let mut out = CGPoint::new(0.0, 0.0);
    unsafe { ax_value(value, 1, (&mut out as *mut CGPoint).cast()) }.then_some((out.x, out.y))
}

fn size_of(value: &CFType) -> Option<(f64, f64)> {
    let mut out = CGSize::new(0.0, 0.0);
    unsafe { ax_value(value, 2, (&mut out as *mut CGSize).cast()) }
        .then_some((out.width, out.height))
}

/// `out` must point at the struct `kind` stands for: 1 CGPoint, 2 CGSize.
unsafe fn ax_value(value: &CFType, kind: u32, out: *mut c_void) -> bool {
    value.type_of() == AXValueGetTypeID() && AXValueGetValue(value.as_CFTypeRef(), kind, out)
}

type Frame = (f64, f64, f64, f64);

struct Walk {
    items: Vec<Value>,
    seen: usize,
    deadline: Instant,
    truncated: bool,
    /// The root's frame. What is scrolled out of it cannot be clicked.
    window: Option<Frame>,
}

impl Walk {
    fn visit(&mut self, element: &CFType, depth: usize) {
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
            return;
        }
        let values: CFArray<CFType> = unsafe { CFArray::wrap_under_create_rule(values) };
        if rc != 0 || values.len() != names.len() {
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
        if depth == 0 {
            self.window = frame;
        }
        let label = [2, 3, 4]
            .into_iter()
            .filter(|i| !(secret && *i == 4))
            .map(text)
            .find(|t| !t.trim().is_empty())
            .unwrap_or_default();
        if let Some(frame) = frame {
            if depth > 0 && worth_listing(&role, &label) && reachable(frame, self.window) {
                self.items.push(item(&role, &label, frame, depth));
            }
        }
        if secret {
            return;
        }
        if let Some(children) = value(7).and_then(|v| v.downcast::<CFArray>()) {
            for child in children.iter() {
                let child = unsafe { CFType::wrap_under_get_rule(*child as CFTypeRef) };
                self.visit(&child, depth + 1);
                if self.truncated {
                    return;
                }
            }
        }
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
}
