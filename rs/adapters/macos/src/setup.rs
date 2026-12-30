//! The window that takes a new user through the permissions and voice input, once.
//!
//! It opens on the first start, and later from the preferences. The guide next
//! to System Settings is `permission.rs`; this decides when to start it and
//! shows how far the user has come.

use crate::{config_store, permission, prefs, screen_read};
use capslockx_core::access::{self, Allowed};
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::time::Duration;

static HTML: &str = include_str!("setup.html");
static WINDOW: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static WEBVIEW: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
/// The window is showing, and a thread keeps it up to date.
static OPEN: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, PartialEq)]
struct State {
    control: bool,
    screen: bool,
    allowed: Allowed,
}

/// Exists once the user has finished with the window. Not a setting: it
/// records what has happened.
fn marker() -> PathBuf {
    config_store::config_path().with_file_name("setup-done")
}

/// Exists from the first showing until the user has finished. macOS reopens clx
/// when Screen Recording is allowed, which is in the middle of the steps.
fn started_marker() -> PathBuf {
    config_store::config_path().with_file_name("setup-started")
}

fn write_marker(marker: PathBuf) {
    let _ = marker.parent().map(std::fs::create_dir_all);
    if let Err(e) = std::fs::write(&marker, "") {
        eprintln!("[CLX] setup: cannot write {}: {e}", marker.display());
    }
}

fn should_show(done: bool, started: bool, has_settings: bool, may_control: bool) -> bool {
    // Someone who updates has settings and the permission; leave them alone.
    // Someone in the middle of the steps can have both as well.
    !done && (started || !(has_settings && may_control))
}

/// On the first start, and until the user has finished, open the window.
/// Returns whether it did. Main thread.
pub fn on_start(may_control: bool) -> bool {
    let has_settings = config_store::config_path().exists();
    let started = started_marker().exists();
    if !should_show(marker().exists(), started, has_settings, may_control) {
        return false;
    }
    // Permissions would go to whatever started clx, so the steps cannot work.
    if !permission::is_own_app() {
        return false;
    }
    let showing = open();
    if showing {
        write_marker(started_marker());
    }
    showing
}

/// Show the window. Main thread. Returns whether it is showing.
pub fn open() -> bool {
    if WINDOW.load(Ordering::Acquire).is_null() {
        // The menu bar, the title and the Dock need about 130 points. If the page does not fit
        // into what is left, it scrolls. Its button is at the end.
        let screen = core_graphics::display::CGDisplay::main().bounds().size;
        let height = 835.0_f64.min(screen.height - 130.0);
        let Some((window, webview)) =
            (unsafe { prefs::web_window(HTML, "Set up CapsLockX", 480.0, height, false) })
        else {
            return false;
        };
        WINDOW.store(window, Ordering::Release);
        WEBVIEW.store(webview, Ordering::Release);
    }
    to_front();
    if !OPEN.swap(true, Ordering::SeqCst) {
        eprintln!("[CLX] setup: opened");
        std::thread::spawn(watch);
        report_voice(false);
    }
    true
}

fn to_front() {
    unsafe { prefs::show_window(WINDOW.load(Ordering::Acquire)) };
}

/// Follow the permissions while the window is open: nothing announces them.
fn watch() {
    let mut shown = None;
    while OPEN.load(Ordering::SeqCst) {
        let state = State {
            control: permission::may_control(),
            // Starts a process each time, so stop once the answer is yes.
            screen: shown.is_some_and(|s: State| s.screen) || screen_read::may_capture(),
            allowed: config_store::clx_do(),
        };
        if shown != Some(state) {
            // System Settings covers the window; come back when a step is done.
            let step_done = shown.is_some_and(|before| {
                (state.control && !before.control) || (state.screen && !before.screen)
            });
            shown = Some(state);
            permission::on_main(move |_| {
                push(state);
                if step_done && OPEN.load(Ordering::SeqCst) {
                    to_front();
                }
            });
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn push(state: State) {
    let state = serde_json::json!({
        "control": state.control, "screen": state.screen,
        "acting": state.allowed.act, "reading": state.allowed.read,
        "capturing": state.allowed.capture, "whole_screen": state.allowed.outside,
    });
    unsafe {
        prefs::eval_js_in(
            WEBVIEW.load(Ordering::Acquire),
            &format!("window.setupState && window.setupState({state})"),
        );
    }
}

/// Tell the page what is allowed now.
fn report_state() {
    std::thread::spawn(|| {
        let state = State {
            control: permission::may_control(),
            screen: screen_read::may_capture(),
            allowed: config_store::clx_do(),
        };
        permission::on_main(move |_| push(state));
    });
}

/// Tell the page whether voice input can work, and install otoji first if the user has asked
/// for that.
fn report_voice(install: bool) {
    std::thread::spawn(move || {
        let voice = prefs::voice_state(install);
        let js = format!("window.setupVoice && window.setupVoice({voice})");
        permission::on_main(move |_| unsafe {
            prefs::eval_js_in(WEBVIEW.load(Ordering::Acquire), &js)
        });
    });
}

/// A message from the page. Main thread. Returns whether it was one of ours.
pub fn handle(cmd: &str, message: &serde_json::Value) -> bool {
    if cmd.starts_with("setup_") {
        eprintln!("[CLX] setup: page sent {cmd}");
    }
    match cmd {
        // The page has loaded, perhaps after the first state was sent.
        "setup_ready" => {
            report_state();
            report_voice(false);
        }
        // It asks every second until voice is ready. Space+V can install otoji too.
        "setup_voice" if OPEN.load(Ordering::SeqCst) => report_voice(false),
        "setup_voice" => {}
        "setup_otoji" => report_voice(true),
        "setup_control" => permission::ask_accessibility(),
        "setup_screen" => {
            std::thread::spawn(|| {
                eprintln!("[CLX] setup: {}", permission::request_screen_recording());
            });
        }
        "setup_acting" | "setup_reading" | "setup_capturing" => {
            let key = match cmd {
                "setup_acting" => access::ACT,
                "setup_reading" => access::READ,
                _ => access::CAPTURE,
            };
            let mut change = serde_json::Map::new();
            let on = message["on"].as_bool().unwrap_or(false);
            change.insert(key.into(), on.into());
            if let Err(e) = config_store::save_changes(&change) {
                eprintln!("[CLX] setup: {key} not saved: {e}");
                report_state(); // the box goes back to what counts
            }
            crate::tray::show_clx_do(config_store::clx_do());
        }
        "setup_done" => {
            OPEN.store(false, Ordering::SeqCst);
            write_marker(marker());
            let _ = std::fs::remove_file(started_marker());
            unsafe { prefs::hide_window(WINDOW.load(Ordering::Acquire)) };
            eprintln!("[CLX] setup: done");
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_new_user_is_guided() {
        assert!(should_show(false, false, false, false), "new");
        assert!(should_show(false, false, false, true), "no settings");
        assert!(should_show(false, false, true, false), "never got through");
        assert!(!should_show(false, false, true, true), "updating");
        assert!(!should_show(true, false, false, false), "said not now");
    }

    #[test]
    fn comes_back_when_macos_reopens_clx_during_the_steps() {
        // Accessibility allowed, and the reading checkbox has saved settings.
        assert!(should_show(false, true, true, true));
        assert!(!should_show(true, true, true, true), "finished");
    }
}
