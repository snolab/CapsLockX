//! Getting macOS's permission for Accessibility and Screen Recording.
//!
//! macOS files a grant under the app's identifier and ties it to the signature
//! of one build. After an update the old entry is still listed, and switched
//! on, but does nothing for the new build. So clx first removes its own old
//! entry, then opens the list with a guide next to it that shows what to do.
//!
//! macOS shows, and grants to, the app *responsible* for a process: whoever
//! launched it. Started from a terminal or a process manager, clx would ask in
//! that program's name. It leaves that program's entries alone.

use capslockx_core::access::Access;
use core_foundation::base::{CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::string::CFString;
use macos_permission_guide::macos::{os_version, probe, settings, trust};
use macos_permission_guide::{
    Grant, GuideEvents, GuideSpec, GuideStrings, Pane, PermissionGuide, Step,
};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSEventMask};
use objc2_foundation::{NSBundle, NSDate, NSDefaultRunLoopMode};
use std::cell::RefCell;
use std::ffi::c_void;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGRequestScreenCaptureAccess() -> bool;
}

/// Block until clx may use Accessibility, helping the user allow it. For the
/// main thread, before the event tap: events are pumped here so that the guide,
/// the setup window and the tray work meanwhile.
pub fn wait_for_accessibility() {
    let setup = crate::setup::on_start(may_control());
    if may_control() {
        return;
    }
    crate::capslock_remap::undo_leftover();
    pass(0.0);
    crate::tray::show_hook_state();
    eprintln!("[CLX] ERROR: Missing Accessibility permission.");
    eprintln!("[CLX]   System Settings → Privacy & Security → Accessibility");
    // The setup window has a button for it.
    if !setup {
        ask_accessibility();
    }
    eprintln!("[CLX] Allow it there and CLX continues by itself (no restart needed).");
    while !may_control() {
        pass(0.5);
    }
    close_guide();
    eprintln!("[CLX] Accessibility permission granted — continuing.");
}

/// Let `seconds` pass on the main thread before `run`, with the menu and the windows
/// working.
pub fn pass(seconds: f64) {
    static LAUNCHED: std::sync::Once = std::sync::Once::new();
    let Some(mtm) = MainThreadMarker::new() else {
        std::thread::sleep(std::time::Duration::from_secs_f64(seconds));
        return;
    };
    // `run` has not been called yet, and until this is done other programs, VoiceOver among
    // them, see no windows of ours.
    LAUNCHED.call_once(|| NSApplication::sharedApplication(mtm).finishLaunching());
    pump(mtm, seconds);
}

/// Open the Accessibility list, with the guide next to it. Main thread.
pub fn ask_accessibility() {
    if may_control() {
        return;
    }
    let pane = Pane::control_apps(os_version());
    match (launched_by(), app(), MainThreadMarker::new()) {
        (None, Some(app), Some(mtm)) => {
            forget("Accessibility", &app.id);
            // From macOS 27.3 this shows no dialog; it puts clx in the list the
            // guide points at.
            if pane == Pane::ProtectionOverride {
                trust::is_trusted(true, Some(trust::ALL_APPLICATIONS));
            }
            guide(
                mtm,
                pane,
                &app.name,
                "{ACCESSIBILITY}",
                || match may_control() {
                    true => Grant::Granted,
                    false => Grant::Missing,
                },
            );
        }
        (other, ..) => {
            if let Some(other) = other {
                eprintln!("[CLX] macOS asks for \"{other}\", which started clx.");
            }
            trust::is_trusted(true, Some(trust::ALL_APPLICATIONS));
        }
    }
    settings::open(pane);
}

/// Whether macOS gives permissions to clx itself, as an app.
pub fn is_own_app() -> bool {
    app().is_some() && launched_by().is_none()
}

pub fn may_control() -> bool {
    trust::is_trusted(false, Some(trust::ALL_APPLICATIONS))
}

/// Whether macOS lets clx do `what` now, to be asked before it tries: without the
/// permission macOS drops the keys and says nothing, and reading can hang.
pub fn able(what: Access) -> Result<(), String> {
    unlocked()?;
    let is_seen = matches!(what, Access::Ocr | Access::Capture | Access::Outside);
    if is_seen {
        crate::screen_read::has_helper()?;
    }
    // Also to know which window is in front.
    let (missing, where_) = if what != Access::Outside && !may_control() {
        (
            "Accessibility",
            "with \"Troubleshooting…\" in the menu of CapsLockX",
        )
    } else if is_seen && !crate::screen_read::may_capture() {
        ("Screen Recording", "in the CapsLockX preferences")
    } else {
        return Ok(());
    };
    Err(format!(
        "no_permission: clx has no {missing} permission. The user can allow it {where_}"
    ))
}

/// The keys of a program would go into the password field of the lock screen.
pub fn unlocked() -> Result<(), String> {
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGSessionCopyCurrentDictionary() -> CFDictionaryRef;
    }
    let session = unsafe { CGSessionCopyCurrentDictionary() };
    if session.is_null() {
        return Ok(());
    }
    let session: CFDictionary<CFString, CFType> =
        unsafe { CFDictionary::wrap_under_create_rule(session) };
    let locked = session.find(CFString::from_static_string("CGSSessionScreenIsLocked"));
    let locked = locked.and_then(|locked| locked.downcast::<CFBoolean>());
    match locked.is_some_and(bool::from) {
        true => Err("locked: the screen is locked".into()),
        false => Ok(()),
    }
}

/// Whether clx itself may record the screen, as of when it started.
pub fn may_capture_since_start() -> bool {
    matches!(probe::screen_recording(), Grant::Granted)
}

/// Handle events for up to `seconds`, as `NSApplication run` will do later.
fn pump(mtm: MainThreadMarker, seconds: f64) {
    let app = NSApplication::sharedApplication(mtm);
    let until = NSDate::dateWithTimeIntervalSinceNow(seconds);
    let mode = unsafe { NSDefaultRunLoopMode };
    while let Some(event) = app.nextEventMatchingMask_untilDate_inMode_dequeue(
        NSEventMask::Any,
        Some(&until),
        mode,
        true,
    ) {
        app.sendEvent(&event);
    }
}

/// Help the user allow Screen Recording. Call it only when clx does not have
/// it. Returns what the user should do next.
pub fn request_screen_recording() -> String {
    static REPLACED: AtomicBool = AtomicBool::new(false);
    if let Some(other) = launched_by() {
        return format!(
            "clx was started by \"{other}\", so macOS would give Screen Recording to that \
             program; quit clx and open the CapsLockX app instead"
        );
    }
    let app = app();
    if let Some(app) = &app {
        // Once: a second press must not undo what the user just allowed.
        if !REPLACED.swap(true, Ordering::SeqCst) {
            forget("ScreenCapture", &app.id);
        }
    }
    let name = app.as_ref().map_or("clx", |app| &app.name).to_string();
    let next = format!(
        "allow {name} under System Settings > Privacy & Security > Screen & System Audio Recording"
    );
    on_main(move |mtm| {
        let pane = Pane::screen_recording(os_version());
        if app.is_none() || pane == Pane::RequestedScreenRecording {
            unsafe { CGRequestScreenCaptureAccess() };
        }
        if app.is_some() {
            guide(
                mtm,
                pane,
                &name,
                "{SCREENANDAUDIOCAPTURE}",
                probe::screen_recording,
            );
        }
        settings::open(pane);
    });
    next
}

// ── The guide ────────────────────────────────────────────────────────────────

thread_local! {
    /// On the main thread. Dropping the guide closes it.
    static GUIDE: RefCell<Option<PermissionGuide>> = const { RefCell::new(None) };
}

fn close_guide() {
    let guide = GUIDE.with(|slot| slot.borrow_mut().take());
    drop(guide);
}

struct Events;

impl GuideEvents for Events {
    fn on_grant(&self, grant: Grant) {
        if grant.is_done() {
            // These may be showing the old answer.
            crate::prefs::report_screen_recording(false);
            crate::agents::look_again();
        }
    }
}

fn guide(
    mtm: MainThreadMarker,
    pane: Pane,
    name: &str,
    list: &'static str,
    is_granted: impl Fn() -> Grant + 'static,
) {
    close_guide();
    let name = name.to_string();
    let strings = GuideStrings {
        title: format!("Allow {name} in {list}"),
        partial: format!("{name} is in the list, but not yet for every app."),
        close: "Close".into(),
        reason: Box::new(move |step| match step {
            Step::TurnOnApp => Some("Not in the list? Click + and add it.".into()),
            Step::AddApp if pane != Pane::ProtectionOverride => {
                Some("Already in the list? Turn on its switch.".into())
            }
            _ => None,
        }),
        step: Box::new(move |step| instruction(step, &name, list)),
    };
    let spec = GuideSpec {
        pane,
        is_granted: Box::new(is_granted),
        strings,
    };
    let guide = PermissionGuide::show(mtm, spec, Events);
    GUIDE.with(|slot| *slot.borrow_mut() = Some(guide));
}

/// `{KEY}` becomes System Settings' own label, in the user's language.
fn instruction(step: Step, name: &str, list: &str) -> String {
    match step {
        Step::DragApp => format!("Drag {name} into the list above."),
        Step::ReplaceApp => {
            format!("Still not allowed? Select {name} in the list, click −, then drag it in again.")
        }
        Step::RemoveApp => format!("Select {name} and click −."),
        Step::OpenList => format!("Click “{list}”."),
        Step::TurnOnApp => format!("Turn on {name}’s switch."),
        Step::AddApp => "Click + below the list.".into(),
        Step::PickApp => {
            format!("Choose {name} under “{{ACCESSIBILITY_ADD_MENU_RECENTLY_REQUESTED}}”.")
        }
        Step::ChooseScope => "Click “{ACCESSIBILITY_ADD_BYPASS}”.".into(),
        Step::LocateApp => format!("Select {name}."),
        Step::ConfirmReview => "Click “{BYPASS_APPROVAL_OK}” on each item.".into(),
        Step::AllowOverride => "Click “{ACCESSIBILITY_BYPASS_ALLOW}”.".into(),
        Step::Authenticate => "Enter your password or use Touch ID.".into(),
    }
}

// ── Who is asking ────────────────────────────────────────────────────────────

struct App {
    id: String,
    name: String,
}

/// The .app bundle clx runs from; `None` for the bare binary.
fn app() -> Option<App> {
    let bundle = NSBundle::mainBundle();
    if !bundle.bundlePath().to_string().ends_with(".app") {
        return None;
    }
    let path = bundle.bundlePath().to_string();
    let file = std::path::Path::new(&path).file_stem()?.to_string_lossy();
    Some(App {
        id: bundle.bundleIdentifier()?.to_string(),
        // What Finder and System Settings show.
        name: display_name(&bundle).unwrap_or_else(|| file.into_owned()),
    })
}

fn display_name(bundle: &NSBundle) -> Option<String> {
    let key = objc2_foundation::ns_string!("CFBundleDisplayName");
    let value = bundle.objectForInfoDictionaryKey(key)?;
    let name = value.downcast::<objc2_foundation::NSString>().ok()?;
    Some(name.to_string())
}

/// Remove this app's own entries from one privacy list, and nobody else's.
fn forget(service: &str, id: &str) {
    // Without an identifier tccutil would clear the list for every app.
    if id.is_empty() {
        return;
    }
    let done = Command::new("/usr/bin/tccutil")
        .args(["reset", service, id])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    eprintln!("[CLX] permission: cleared old {service} entries for {id}: {done:?}");
}

/// Run `work` on the main thread, soon.
pub fn on_main(work: impl FnOnce(MainThreadMarker) + Send + 'static) {
    extern "C" {
        static _dispatch_main_q: c_void;
        fn dispatch_async_f(queue: *mut c_void, ctx: *mut c_void, work: extern "C" fn(*mut c_void));
    }
    type Work = Box<dyn FnOnce(MainThreadMarker) + Send>;
    extern "C" fn call(ctx: *mut c_void) {
        let work = unsafe { Box::from_raw(ctx as *mut Work) };
        if let Some(mtm) = MainThreadMarker::new() {
            work(mtm);
        }
    }
    let work: Box<Work> = Box::new(Box::new(work));
    unsafe {
        dispatch_async_f(
            std::ptr::addr_of!(_dispatch_main_q) as *mut c_void,
            Box::into_raw(work) as *mut c_void,
            call,
        );
    }
}

/// The program macOS holds responsible for clx, if that is not clx itself.
pub fn launched_by() -> Option<String> {
    // Not in any header, so looked up rather than linked; without it, assume
    // the ordinary case.
    let find = unsafe {
        libc::dlsym(
            libc::RTLD_DEFAULT,
            c"responsibility_get_pid_responsible_for_pid".as_ptr(),
        )
    };
    if find.is_null() {
        return None;
    }
    let find: extern "C" fn(libc::pid_t) -> libc::pid_t = unsafe { std::mem::transmute(find) };
    let own = std::process::id() as libc::pid_t;
    let responsible = find(own);
    (responsible > 0 && responsible != own).then(|| name_of(responsible))
}

fn name_of(pid: libc::pid_t) -> String {
    let mut name = [0u8; 256];
    let n = unsafe { libc::proc_name(pid, name.as_mut_ptr().cast::<c_void>(), name.len() as u32) };
    match n {
        1.. => String::from_utf8_lossy(&name[..n as usize]).into_owned(),
        _ => format!("process {pid}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_a_process() {
        assert!(!name_of(std::process::id() as i32).is_empty());
        assert_eq!(name_of(-1), "process -1");
    }

    #[test]
    fn the_lock_can_be_asked_about() {
        // A machine that runs tests may have no session at all; then nothing is locked.
        let locked = Err("locked: the screen is locked".to_owned());
        assert!([Ok(()), locked].contains(&unlocked()));
    }

    #[test]
    fn a_bare_binary_has_no_entries_to_clear() {
        assert!(app().is_none());
    }

    #[test]
    fn instructions_name_the_app() {
        let text = instruction(Step::DragApp, "CapsLockX Dev (x)", "{ACCESSIBILITY}");
        assert_eq!(text, "Drag CapsLockX Dev (x) into the list above.");
        let text = instruction(Step::PickApp, "A", "L");
        assert!(text.contains("“{ACCESSIBILITY_ADD_MENU_RECENTLY_REQUESTED}”"));
    }
}
