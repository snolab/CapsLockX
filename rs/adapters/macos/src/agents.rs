//! The window that shows how to connect an agent: a text to copy, what it may do, and whether
//! one listens. CLX+M opens it while nobody does, see `capslockx_core::calls`.

use crate::{config_store, permission, prefs, screen_read};
use capslockx_core::access::{self, Allowed};
use capslockx_core::calls::Calls;
use capslockx_core::platform::Platform;
use clx_ipc::{clx_do, prompt};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::time::Duration;

static HTML: &str = include_str!("agents.html");
static WINDOW: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
static WEBVIEW: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());
/// The window is showing, and a thread keeps it up to date.
static OPEN: AtomicBool = AtomicBool::new(false);

#[derive(Clone, PartialEq)]
struct State {
    allowed: Allowed,
    agents: Vec<String>,
    /// Who listened last, if nobody does.
    last: Option<String>,
}

impl State {
    fn now() -> Self {
        Self {
            allowed: config_store::clx_do(),
            agents: Calls::shared().names(),
            last: Calls::shared().last(),
        }
    }
}

/// Opens it, or closes it if it `may_close` and the user has it in front. From any thread.
pub fn introduce(may_close: bool) {
    permission::on_main(move |_| {
        let window = WINDOW.load(Ordering::Acquire);
        match may_close && unsafe { prefs::has_the_focus(window) } {
            true => unsafe { prefs::hide_window(window) },
            false => open(),
        }
    });
}

/// Main thread.
pub fn open() {
    if WINDOW.load(Ordering::Acquire).is_null() {
        // As in `setup`: what does not fit has to be scrolled.
        let screen = core_graphics::display::CGDisplay::main().bounds().size;
        let height = 660.0_f64.min(screen.height - 130.0);
        let made = unsafe { prefs::web_window(HTML, "Connect an agent", 940.0, height, true) };
        let Some((window, webview)) = made else {
            return;
        };
        WINDOW.store(window, Ordering::Release);
        WEBVIEW.store(webview, Ordering::Release);
    }
    unsafe { prefs::show_window(WINDOW.load(Ordering::Acquire)) };
    if !OPEN.swap(true, Ordering::SeqCst) {
        std::thread::spawn(watch);
    }
}

/// Nothing announces that an agent has come, or that a switch was changed elsewhere.
fn watch() {
    let mut shown = None;
    while OPEN.load(Ordering::SeqCst) {
        let state = State::now();
        if shown.as_ref() != Some(&state) {
            shown = Some(state.clone());
            permission::on_main(move |_| push(&state));
        }
        permission::on_main(|_| {
            let is_open = unsafe { prefs::is_open(WINDOW.load(Ordering::Acquire)) };
            OPEN.store(is_open, Ordering::SeqCst);
        });
        std::thread::sleep(Duration::from_millis(500));
    }
}

fn tell(js: &str) {
    unsafe { prefs::eval_js_in(WEBVIEW.load(Ordering::Acquire), js) };
}

fn push(state: &State) {
    let allowed = state
        .allowed
        .switches()
        .map(|(key, on)| (key.to_owned(), on.into()));
    let state = serde_json::json!({
        "prompt": prompt(&clx_do()),
        "allowed": serde_json::Map::from_iter(allowed),
        "agents": state.agents,
        "last": state.last,
    });
    tell(&format!(
        "window.agentsState && window.agentsState({state})"
    ));
}

/// A message from the page. Main thread. Returns whether it was one of ours.
pub fn handle(cmd: &str, message: &serde_json::Value) -> bool {
    match cmd {
        // The page has loaded, perhaps after the first state was sent.
        "agents_ready" => push(&State::now()),
        "agents_copy" => {
            crate::output::MacPlatform.set_clipboard_text(&prompt(&clx_do()));
            tell("window.agentsCopied()");
        }
        "agents_set" => {
            let key = message["key"].as_str().unwrap_or_default();
            let on = message["on"].as_bool().unwrap_or(false);
            if Allowed::NOTHING
                .switches()
                .iter()
                .any(|(known, _)| *known == key)
            {
                switch(key, on);
            }
        }
        _ => return false,
    }
    true
}

fn switch(key: &str, on: bool) {
    let mut change = serde_json::Map::new();
    change.insert(key.into(), on.into());
    let saved = config_store::save_changes(&change);
    crate::tray::show_clx_do(config_store::clx_do());
    if let Err(e) = saved {
        eprintln!("[CLX] agents: {key} not saved: {e}");
        push(&State::now()); // the box goes back to what counts
        return remark(Some(&format!("Not saved: {e}")));
    }
    if key != access::CAPTURE && key != access::READ {
        return remark(None);
    }
    // Pictures, and the texts in them, also need macOS to allow them. It starts a program, so
    // not on this thread.
    std::thread::spawn(move || {
        let missing = on && !screen_read::may_capture();
        let next = missing.then(permission::request_screen_recording);
        let next = next.map(|next| format!("For pictures and the texts in them, {next}."));
        permission::on_main(move |_| remark(next.as_deref()));
    });
}

/// macOS has allowed something, perhaps what the remark asks for.
pub fn look_again() {
    std::thread::spawn(|| {
        if screen_read::may_capture() {
            permission::on_main(|_| remark(None));
        }
    });
}

/// Below the switches: why one does not work yet. Main thread.
fn remark(text: Option<&str>) {
    let text = serde_json::json!(text);
    tell(&format!(
        "window.agentsRemark && window.agentsRemark({text})"
    ));
}
