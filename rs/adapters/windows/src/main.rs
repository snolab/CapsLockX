#![windows_subsystem = "windows"]

//! CapsLockX – Windows adapter entry point.
//!
//! Build (debug):   cargo build -p capslockx-windows
//! Build (release): cargo build -p capslockx-windows --release

mod alt_tab;
mod commands;
mod config_store;
mod cursor_visibility;
mod hook;
mod layout;
mod output;
mod overlay;
mod picture;
mod prefs_window;
mod programs;
mod prompt_window;
mod raw_input;
mod release_state;
mod screen_read;
mod self_update;
mod shm;
mod sign;
mod typed_text;
mod vd_api;
mod vk;

use std::path::Path;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetForegroundWindow, MessageBoxW, PostMessageW, SetForegroundWindow, ShowWindow,
    MB_ICONWARNING, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, SW_RESTORE, WM_CLOSE,
};

use capslockx_core::access::Allowed;
use tauri::image::Image;
use tauri::menu::MenuItem;
use tauri::tray::TrayIconId;
use tauri::{AppHandle, Wry};

// ── Embedded tray icons ─────────────────────────────────────────────────────

static ICON_OFF: &[u8] = include_bytes!("../../../../Data/XIconWhite.ico");
static ICON_ON: &[u8] = include_bytes!("../../../../Data/XIconBlue.ico");
/// With a dot, while programs may do something through `clx-do`.
static ICON_OFF_MARKED: &[u8] = include_bytes!("../../../../Data/XIconWhiteMarked.png");
static ICON_ON_MARKED: &[u8] = include_bytes!("../../../../Data/XIconBlueMarked.png");

// ── Global AppHandle so hook.rs can update the tray icon ────────────────────

static APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();

/// Set when main() is about to return so background helper threads
/// (e.g. the quit-watch thread) can exit their poll loops cleanly instead
/// of blocking forever on kernel waits.
static SHUTDOWN: AtomicBool = AtomicBool::new(false);

const TRAY_ID: &str = "main";

/// CapsLockX mode is on.
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// What programs may do through `clx-do`, as the tray shows it.
static CLX_DO: Mutex<Allowed> = Mutex::new(Allowed::NOTHING);
static CLX_DO_ITEM: OnceLock<MenuItem<Wry>> = OnceLock::new();

/// Switch tray icon between on (blue) and off (white).
///
/// Marshalled onto the UI thread. `tray-icon`'s Windows `set_icon` ends with
/// a synchronous `SendMessageW` to the tray's hidden window, which lives on
/// the event-loop thread. That thread also owned the WH_KEYBOARD_LL hook until
/// the hook got a thread of its own, so calling it from the tray worker parked
/// the worker in a cross-thread wait *into the hook thread* on every mode edge.
/// That was the shape of the 3-way GUI-lock deadlock `hook.rs` warns about, and
/// the prime suspect for the unkillable 2-thread wedge (tmp/2026-09-11-clx-
/// wedge-incident.md). `run_on_main_thread` only posts to the event loop, so
/// the worker never blocks on the UI thread, and `set_icon` runs on the thread
/// that owns the icon, which is what the crate expects anyway.
pub fn update_tray_icon(active: bool) {
    ACTIVE.store(active, Ordering::Relaxed);
    let Some(app) = APP_HANDLE.get() else { return };
    let _ = app.run_on_main_thread(show_icon);
}

fn clx_do() -> Allowed {
    *CLX_DO.lock().unwrap_or_else(|e| e.into_inner())
}

/// Show what programs may do: with a dot on the icon, and with words in the menu. From any
/// thread, and cheap while it stays the same.
pub fn show_clx_do(allowed: Allowed) {
    let mut kept = CLX_DO.lock().unwrap_or_else(|e| e.into_inner());
    if std::mem::replace(&mut *kept, allowed) == allowed {
        return;
    }
    drop(kept);
    let Some(app) = APP_HANDLE.get() else { return };
    let _ = app.run_on_main_thread(|| {
        show_icon();
        if let Some(item) = CLX_DO_ITEM.get() {
            let (title, works) = about_clx_do(clx_do());
            let _ = item.set_text(title);
            let _ = item.set_enabled(works);
        }
    });
}

/// The words for it in the menu, and whether one can choose them.
fn about_clx_do(allowed: Allowed) -> (String, bool) {
    match allowed.any() {
        true => (format!("Turn off clx-do ({})", allowed.in_words()), true),
        false => ("clx-do is off".into(), false),
    }
}

/// Tell the user something that must not be missed, without waiting for an answer.
fn tell(what: String) {
    hook::crash_log_sync(&format!("[tray] {what}"));
    // Not on the thread of the icon, which must go on.
    std::thread::spawn(move || unsafe {
        let how = MB_OK | MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST;
        MessageBoxW(None, &HSTRING::from(what), w!("CapsLockX"), how);
    });
}

/// The actual icon swap. Must run on the event-loop thread -- see above.
fn show_icon() {
    let Some(app) = APP_HANDLE.get() else { return };
    let id = TrayIconId::new(TRAY_ID);
    let Some(tray) = app.tray_by_id(&id) else {
        return;
    };
    let bytes = match (ACTIVE.load(Ordering::Relaxed), clx_do().any()) {
        (false, false) => ICON_OFF,
        (true, false) => ICON_ON,
        (false, true) => ICON_OFF_MARKED,
        (true, true) => ICON_ON_MARKED,
    };
    if let Ok(icon) = Image::from_bytes(bytes) {
        let _ = tray.set_icon(Some(icon));
    }
}

/// A window of clx, always as a SEPARATE process: clx itself again, as `clx prefs-window`
/// or `clx agents-window`. That shows a native Slint window, which starts in ~100ms.
///
/// It MUST be a separate process: an in-process WebView2 window makes Windows stop
/// delivering WH_KEYBOARD_LL while focused, killing all hotkeys. It does not have to be a
/// separate *file*, and a portable clx is one executable on a USB stick.
pub struct OwnWindow {
    /// The command of clx that shows it.
    command: &'static str,
    title: PCWSTR,
    /// The process we spawned, while it's still running.
    ///
    /// Tracking the child — instead of only looking for its window — is what makes the
    /// toggle reliable during the ~100ms (Slint) to ~2s (WebView2) before the window
    /// actually exists: a quick second Space+, would otherwise find no window yet and spawn
    /// a duplicate, which is exactly how prefs windows piled up.
    child: Mutex<Option<Child>>,
}

// The title is static text.
unsafe impl Sync for OwnWindow {}

/// Falls back to the WebView2/Tauri prefs, with the same title, when Slint cannot start.
pub static PREFS: OwnWindow = OwnWindow::new("prefs-window", w!("CapsLockX Preferences"));

/// How to connect an agent.
pub static AGENTS: OwnWindow = OwnWindow::new("agents-window", w!("Connect an agent"));

impl OwnWindow {
    const fn new(command: &'static str, title: PCWSTR) -> Self {
        Self {
            command,
            title,
            child: Mutex::new(None),
        }
    }

    fn child(&self) -> MutexGuard<'_, Option<Child>> {
        self.child.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Brings one to the front that is open already.
    pub fn open(&self) {
        let mut child = self.child();
        match self.is_there(&mut child) {
            true => self.focus(),
            false => *child = self.spawn(),
        }
    }

    /// Space+,: a toggle, not an "open another one" key.
    pub fn toggle(&self) {
        let mut child = self.child();
        match self.is_there(&mut child) {
            true => self.close(&mut child),
            false => *child = self.spawn(),
        }
    }

    /// Closes it only if the user has it in front.
    pub fn show_or_close(&self) {
        let front = unsafe { GetForegroundWindow() };
        match self.find() == Some(front) {
            true => self.close(&mut self.child()),
            false => self.open(),
        }
    }

    /// If we spawned it, OR if a window is up that we did NOT spawn. The second check
    /// matters: a window survives a clx restart or self-update (and can be launched
    /// directly), leaving our tracked slot empty — without it, the next press cheerfully
    /// opens a second window beside the first.
    fn is_there(&self, slot: &mut Option<Child>) -> bool {
        let runs = |child: &mut Child| matches!(child.try_wait(), Ok(None));
        if slot.as_mut().is_some_and(runs) {
            return true;
        }
        // It has exited, e.g. the user closed the window.
        *slot = None;
        self.find().is_some()
    }

    fn spawn(&self) -> Option<Child> {
        let exe = std::env::current_exe().ok()?;
        Command::new(exe)
            .arg(self.command)
            // So that it ends with us, if we exit/crash/self-update while it's open —
            // otherwise it orphans and lingers.
            .env("CLX_PARENT_PID", std::process::id().to_string())
            .spawn()
            .ok()
    }

    fn find(&self) -> Option<HWND> {
        let found = unsafe { FindWindowW(PCWSTR::null(), self.title) };
        found.ok().filter(|window| !window.0.is_null())
    }

    fn close(&self, slot: &mut Option<Child>) {
        let asked = self
            .find()
            .is_some_and(|it| unsafe { PostMessageW(it, WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok());
        if let Some(mut child) = slot.take() {
            if !asked {
                // Window isn't up yet — kill the starting process instead.
                let _ = child.kill();
            }
            // Deliberately no wait(): this can run on the WH_KEYBOARD_LL hook
            // thread, and blocking there risks Windows silently dropping our hook.
            // Dropping a Child on Windows just closes the handle — no zombie.
        }
    }

    fn focus(&self) {
        if let Some(window) = self.find() {
            unsafe {
                let _ = ShowWindow(window, SW_RESTORE);
                let _ = SetForegroundWindow(window);
            }
        }
    }
}

/// `clx agents-window`.
fn show_agents_window() {
    let prompt = clx_ipc::prompt(&clx_ipc::clx_do());
    let shown = clx_prefs_slint::agents::run(clx_prefs_slint::agents::Clx {
        prompt: prompt.clone(),
        elevated: is_elevated(),
        copy: Box::new(output::copy),
        listening: Box::new(listening),
    });
    if let Err(error) = shown {
        eprintln!("[CLX] native agents window failed: {error}");
        let next = match output::copy(&prompt) {
            true => {
                "What your agent needs to know is on the clipboard now: paste it into the agent."
            }
            false => &format!("Give this to your agent:\n\n{prompt}"),
        };
        let what = format!("CapsLockX could not open its window.\n\n{next}");
        let how = MB_OK | MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST;
        unsafe { MessageBoxW(None, &HSTRING::from(what), w!("CapsLockX"), how) };
    }
}

/// For CLX+M, in the clx that runs.
fn listening() -> clx_prefs_slint::agents::Listening {
    let caps = clx_ipc::ask("? caps").ok().flatten().unwrap_or_default();
    let caps: serde_json::Value = serde_json::from_str(&caps).unwrap_or_default();
    let name = |name: &serde_json::Value| name.as_str().map(str::to_owned);
    let names = caps["agents"].as_array().into_iter().flatten();
    clx_prefs_slint::agents::Listening {
        names: names.filter_map(name).collect(),
        last: name(&caps["last_agent"]),
    }
}

fn print_help() {
    write_to_console();
    println!(
        "\
CapsLockX \u{2014} keyboard productivity tool

USAGE:
  clx                         start CapsLockX
  clx quit                    let the running one end, and give the keyboard back
  clx unstick                 free the keyboard from one that was killed
  clx bindings                your own key bindings, and what is wrong with them
  clx plugin <cmd> [args]     run a plugin, and do what it prints
  clx --version

{}
",
        clx_ipc::ABOUT
    );
}

/// This is no console program, so Windows gives it no output when a shell starts it
/// directly. Use the console of that shell, unless the output goes somewhere already.
fn write_to_console() {
    use windows::core::w;
    use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::Console::{
        AttachConsole, GetStdHandle, SetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE,
    };
    unsafe {
        if GetStdHandle(STD_OUTPUT_HANDLE).is_ok_and(|out| !out.is_invalid()) {
            return;
        }
        if AttachConsole(ATTACH_PARENT_PROCESS).is_err() {
            return;
        }
        let access = (GENERIC_READ | GENERIC_WRITE).0;
        let nothing = FILE_FLAGS_AND_ATTRIBUTES(0);
        if let Ok(out) = CreateFileW(
            w!("CONOUT$"),
            access,
            FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            nothing,
            None,
        ) {
            let _ = SetStdHandle(STD_OUTPUT_HANDLE, out);
        }
        println!();
    }
}

/// Footer text shown in the native prefs window: "CapsLockX v<ver> · built <ts>".
fn prefs_version_line() -> String {
    let ver = env!("CARGO_PKG_VERSION");
    let built = std::env::current_exe()
        .ok()
        .and_then(|p| std::fs::metadata(&p).ok())
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| {
            // seconds -> "YYYY-MM-DD" (UTC), civil-from-days (Howard Hinnant).
            let days = (d.as_secs() / 86400) as i64;
            let z = days + 719468;
            let era = if z >= 0 { z } else { z - 146096 } / 146097;
            let doe = z - era * 146097;
            let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
            let y = yoe + era * 400;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            let mp = (5 * doy + 2) / 153;
            let dd = doy - (153 * mp + 2) / 5 + 1;
            let mm = if mp < 10 { mp + 3 } else { mp - 9 };
            let y = if mm <= 2 { y + 1 } else { y };
            format!("{:04}-{:02}-{:02}", y, mm, dd)
        })
        .unwrap_or_default();
    if built.is_empty() {
        format!("CapsLockX v{ver}")
    } else {
        format!("CapsLockX v{ver} · built {built}")
    }
}

fn main() {
    // Log panics to file since we're a windows subsystem app with no console.
    // Panics use the synchronous logger so they're recorded even if the async
    // writer isn't running (CLX_DEBUG disabled, or panic before init). The
    // record also goes to the durable `%LOCALAPPDATA%\CapsLockX\crash.log` so a
    // post-mortem days later still has the message + location even after TEMP is
    // wiped. Thread name is included because panics that unwind across an
    // `extern "system"` callback (WndProc / the LL keyboard hook / a COM vtable
    // up-call) abort the whole process, and the thread tells us which boundary.
    std::panic::set_hook(Box::new(|info| {
        let thread = std::thread::current();
        let tname = thread.name().unwrap_or("<unnamed>");
        let ver = self_update::version_string();
        hook::crash_log_sync(&format!("[PANIC] {ver} thread '{tname}' {info}"));
    }));
    hook::init_debug_log();
    hook::debug_log("[main] started");
    // ── CLI subcommands (delegate to external tools, no GUI) ───────────
    if let Some(cmd) = std::env::args().nth(1) {
        match cmd.as_str() {
            "--help" | "-h" | "help" => {
                print_help();
                return;
            }
            // Print version + build commit and exit.
            "--version" | "-V" | "version" => {
                write_to_console();
                self_update::print_version();
                return;
            }
            // Out-of-process preferences window. MUST be handled here, before
            // kill_previous / elevation / hook install — this subprocess shares
            // the clx.exe name but must NOT touch the running main instance or
            // install a keyboard hook. It only shows the prefs UI.
            "prefs-window" => {
                // Native Slint, linked in. Falls back to the WebView2 window
                // only if it cannot start, so a broken UI never costs you
                // access to your settings.
                let args = vec![prefs_version_line()];
                if let Err(error) = clx_prefs_slint::run(&args) {
                    eprintln!("[CLX] native prefs window failed ({error}); using WebView2");
                    prefs_window::run();
                }
                return;
            }
            // The same for the window that shows how to connect an agent.
            "agents-window" => {
                show_agents_window();
                return;
            }
            // Out-of-process brainstorm prompt window. Like prefs-window, this
            // must NOT install a hook or touch the running instance — it only
            // shows the input UI and writes the result to the temp file given as
            // the final argument.  Usage: clx prompt-window <title> <msg> <prefill> <out_path>
            "prompt-window" => {
                let title = std::env::args().nth(2).unwrap_or_default();
                let message = std::env::args().nth(3).unwrap_or_default();
                let prefill = std::env::args().nth(4).unwrap_or_default();
                let out_path = std::env::args().nth(5).unwrap_or_default();
                let args = vec![
                    title.clone(),
                    message.clone(),
                    prefill.clone(),
                    out_path.clone(),
                ];
                if let Err(error) = clx_prompt_slint::run(&args) {
                    eprintln!("[CLX] native prompt window failed ({error}); using WebView2");
                    prompt_window::run(title, message, prefill, out_path);
                }
                return;
            }
            // Out-of-process brainstorm streaming overlay. Reads the shared text
            // region and renders it; never installs a hook.
            "overlay-window" => {
                overlay::run();
                return;
            }
            // Read-only diagnostic: acquire the virtual-desktop COM interface on
            // this (main, hook-less) thread and dump version / count / current
            // index / GUIDs (exercises GetCurrentDesktop + GetDesktops without
            // switching). Result goes to %TEMP%\capslockx_vd.log.
            // Stop a running instance cleanly, so it uninstalls its keyboard
            // hook on the way out. Scripts and build steps must use this rather
            // than taskkill — see `SharedState::request_quit` for what killing it
            // from outside costs.
            "quit" => {
                write_to_console();
                if shm::SharedState::request_quit() {
                    println!("clx: asked the running instance to quit");
                } else {
                    println!("clx: no running instance");
                }
                return;
            }
            // Recovery for "my space bar stopped working": free the keyboard from
            // a clx that was killed from outside and will not finish dying. See
            // `SharedState::unstick_others`. No reboot required.
            "unstick" => {
                write_to_console();
                let (suspended, unreachable) = shm::SharedState::unstick_others();
                if suspended == 0 && unreachable == 0 {
                    println!("clx unstick: nothing stuck");
                } else {
                    println!("clx unstick: {suspended} freed, {unreachable} unreachable");
                    if unreachable > 0 {
                        println!("clx unstick: re-run from an administrator shell for the rest");
                    }
                }
                return;
            }
            // Show what the bindings file parsed to, and what it could not.
            //
            // Worth a subcommand because the alternative is a user editing a file
            // and getting no signal at all: a mistyped line simply never fires,
            // which is indistinguishable from the feature being broken.
            "bindings" => {
                write_to_console();
                let path = config_store::bindings_path();
                println!("bindings file: {}", path.display());
                if !path.exists() {
                    println!("  (does not exist — create it to bind gestures)");
                    println!("\nexample:");
                    println!("  # trigger+key   what to run");
                    println!("  p              plugin clx-genpw dpw");
                    println!("  space+;        plugin clx-genpw qpw");
                    return;
                }
                let parsed = config_store::load_bindings();
                println!(
                    "  {} binding(s), {} problem(s)",
                    parsed.len(),
                    parsed.problems.len()
                );
                return;
            }
            "vd-test" => {
                vd_api::log_line("[vd_api] vd-test");
                vd_api::dump();
                return;
            }
            // Run a plugin: spawn it and perform whatever effects it writes
            // to stdout. This is the entire plugin contract — any program that
            // can print a line can extend CLX, and CLX learns nothing about
            // what the program is for. See lab/plugins.
            //   clx plugin <command> [args...]
            "plugin" => {
                let argv: Vec<String> = std::env::args().skip(2).collect();
                let Some((command, rest)) = argv.split_first() else {
                    eprintln!("usage: clx plugin <command> [args...]");
                    hard_exit(2);
                };
                let platform = output::WinPlatform::new();
                match capslockx_core::plugin::run(command, rest, &platform) {
                    capslockx_core::plugin::Outcome::Exited(code) => hard_exit(code.max(0) as u32),
                    capslockx_core::plugin::Outcome::NotStarted(why) => {
                        eprintln!("clx plugin: {why}");
                        hard_exit(127);
                    }
                }
            }
            // Drive the clx that is already running, as `clx-do` does. Like the
            // other subcommands, prints only when launched with inherited
            // output; `clx-do` is a real console program.
            "do" => {
                let args: Vec<String> = std::env::args().skip(2).collect();
                std::process::exit(clx_ipc::cli("clx do", &args));
            }
            "run" => {
                let args: Vec<String> = std::env::args().skip(2).collect();
                std::process::exit(clx_ipc::cli_run("clx run", &args));
            }
            // What CLX+Z would actually cycle through, and what it hides.
            //
            // The cycling-flood bugs all came down to landing on a window that
            // then swallowed the keyboard, and each round of diagnosis had to
            // guess at the window list from the outside. This prints it, without
            // touching focus.
            "windows" => {
                output::dump_window_list();
                return;
            }
            // Dev smoke test for the overlay pipeline (no LLM needed).
            "overlay-selftest" => {
                overlay::selftest();
                return;
            }
            "read-screen-text" => {
                let tool = Path::new(r".\rs\target\release\clx-screen-reader.exe");
                let tool_alt = Path::new(r".\clx-screen-reader.exe");
                let exe = if tool.exists() {
                    tool
                } else if tool_alt.exists() {
                    tool_alt
                } else {
                    eprintln!("error: clx-screen-reader.exe not found");
                    std::process::exit(1);
                };
                let status = Command::new(exe).status().unwrap_or_else(|e| {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                });
                std::process::exit(status.code().unwrap_or(1));
            }
            // Starting would end the clx that runs, which nobody means who asks for
            // something that does not exist.
            word if !word.starts_with('-') => {
                write_to_console();
                println!("clx: there is no `{word}`. `clx --help` lists what there is");
                std::process::exit(64);
            }
            _ => {}
        }
    }

    // Clear any `clx.exe.old-<pid>` sidecar left by a prior self-update swap.
    self_update::cleanup_old_binaries();

    // ── Ensure only one instance runs at a time. ───────────────────────
    // If we hit a previous instance we can't terminate (it's elevated and
    // we're not), re-launch self elevated and let the elevated child retry.
    // This mirrors the AHK version's behavior of UAC-prompting on demand.
    let needs_elevation_for_kill = shm::SharedState::kill_previous();
    hook::debug_log("[main] stage: previous instance handled");

    // ── Elevate to admin if configured, or if a stuck old instance demands it ─
    let cfg_pre = config_store::load();
    if (cfg_pre.request_admin || needs_elevation_for_kill) && !is_elevated() {
        if needs_elevation_for_kill {
            eprintln!(
                "[CLX] previous elevated instance detected — requesting elevation to kill it"
            );
        } else {
            eprintln!("[CLX] requesting elevation …");
        }
        relaunch_elevated();
        return;
    }

    let cfg = config_store::load();

    // Background: log version, auto-upgrade (git pull --ff-only) and rebuild if
    // the local checkout has moved ahead of this binary. No-op for released
    // (non-git) binaries. Runs off-thread so it never delays hotkey startup, and
    // relaunches fully detached so it can't couple clx to our launching session.
    self_update::spawn_check(cfg.auto_rebuild);
    // Stage markers. Everything between `[main] started` and `[main] hook
    // installed` is time during which clx is running but deaf, so each stage
    // that can block says when it finished. Debug-gated, so free in production.
    hook::debug_log("[main] stage: config loaded, self-update spawned");

    // Opt-in via CLX_INJECT_THREAD=1; a no-op otherwise. See `start_injector`.
    output::start_injector();

    // Notes from the failure that made it opt-in — 2026-09-25.
    //
    // With the dedicated thread on, a Space *tap* was suppressed on both halves
    // and the replacement Space never arrived, so the space bar simply stopped
    // working. The queue was blamed first, but logging every batch showed that it
    // delivers them all. A Space did get lost in the engine: `release_missed_key`
    // claimed the tap and typed nothing. That is repaired.
    //
    // Without the flag `send` injects inline, which is the long-standing
    // behaviour — including its hazard of injecting from the hook callback. A
    // freeze after nineteen hours is a far better failure than a keyboard with no
    // space bar, so the flag stays until the queue path has earned the default.

    hook::init_engine(cfg.clone().into_clx_config());
    // User gestures. Absent for most people; cheap to load and reported either way
    // so a typo in the file is visible rather than a binding that does nothing.
    let user_bindings = config_store::load_bindings();
    // Typed triggers (`#DPW#`) watch what reaches the app; key bindings are
    // dispatched by the engine. Same file, two mechanisms.
    typed_text::start(user_bindings.hotstrings());
    hook::engine().set_bindings(user_bindings);
    hook::debug_log("[main] stage: engine ready");

    // Create shared memory for IPC with AHK before installing the hook.
    if let Some(shm) = shm::SharedState::create() {
        eprintln!("[CLX] shared memory IPC created");
        hook::init_shared_state(shm);
    } else {
        eprintln!("[CLX] shared memory creation failed (standalone mode)");
    }

    hook::debug_log("[main] stage: shared memory done");

    vd_api::init();
    hook::debug_log("[main] stage: vd_api ready");

    // Spawn AHK modules only when --with-ahk is passed.
    // WH_KEYBOARD_LL hooks are called most-recent-first (LIFO), so installing
    // our hook AFTER AHK ensures Rust gets first crack at every key.
    // We use a named Win32 event so AHK signals us when it's truly ready
    // instead of sleeping for an arbitrary duration.
    let with_ahk = std::env::args().any(|a| a == "--with-ahk");
    let ahk_ready_event = if with_ahk {
        unsafe {
            use windows::core::w;
            use windows::Win32::System::Threading::CreateEventW;
            CreateEventW(None, true, false, w!("CapsLockX_AhkReady")).ok()
        }
    } else {
        None
    };
    let mut ahk_child = if with_ahk { spawn_ahk() } else { None };
    // Store AHK PID in shared memory so the next instance can kill it.
    if let Some(ref child) = ahk_child {
        if let Some(shm) = hook::get_shared_state() {
            shm.write_ahk_pid(child.id());
        }
    }
    if ahk_child.is_some() {
        if let Some(ev) = &ahk_ready_event {
            unsafe {
                use windows::Win32::System::Threading::WaitForSingleObject;
                WaitForSingleObject(*ev, 10_000); // wait up to 10s
            }
        }
    }
    if let Some(ev) = ahk_ready_event {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(ev);
        }
    }
    // Spawn the tray/cursor worker BEFORE install_hook so the first hook
    // callback already has a channel to send edge events into. The worker
    // absorbs all Tauri and SystemParametersInfoW work that used to run
    // inside the WH_KEYBOARD_LL callback — keeping the hook callback fast
    // and avoiding deadlocks that could leave the process unkillable.
    hook::init_tray_worker();
    hook::debug_log("[main] stage: tray worker spawned");

    // Install the hook BEFORE Tauri init, which takes ~15s. The hook has a
    // thread of its own that pumps its messages, so it works from here on.
    hook::install_hook();
    hook::debug_log("[main] hook installed");
    let engine = hook::engine();

    capslockx_core::control::start(std::sync::Arc::new(output::WinPlatform::new()));

    tauri::Builder::default()
        .manage(engine)
        .setup(|app| {
            use tauri::menu::{MenuBuilder, MenuItemBuilder};
            use tauri::tray::TrayIconBuilder;

            // Store the handle so hook.rs can update the tray icon.
            let _ = APP_HANDLE.set(app.handle().clone());

            // Watch the quit event so a new instance can ask us to exit cleanly.
            // Uses a 500 ms polling wait instead of INFINITE so the thread
            // observes the SHUTDOWN flag during normal shutdown and exits
            // cleanly, rather than sitting in a kernel wait forever.
            //
            // Leaving via `hard_exit` rather than `app_handle.exit(0)` is the
            // whole point. Tauri's exit runs a full teardown, which is exactly
            // what deadlocks (see hard_exit), so the old instance could not
            // finish within the 1500 ms `kill_previous` waits — and was then
            // TerminateProcess'd **with its keyboard hook still installed**.
            // Nothing can remove another process's hook, and the corpse's threads
            // sit in win32k so it never finishes dying, so that orphaned hook
            // lives on: still suppressing Space as a CLX trigger, no longer
            // injecting the replacement. The user loses their space bar and only
            // a reboot brings it back.
            //
            // That happened repeatedly, and it is self-inflicted: every
            // self-update relaunch replaces the instance, so each one was one
            // more orphaned hook. `hard_exit` uninstalls the hook first and then
            // leaves immediately, so there is nothing left to orphan.
            if let Some(evt) = shm::SharedState::create_quit_event() {
                let raw = evt.0 as usize; // extract raw ptr for Send
                let _ = std::thread::Builder::new()
                    .name("clx-quit-watch".into())
                    .spawn(move || {
                        use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
                        use windows::Win32::System::Threading::WaitForSingleObject;
                        unsafe {
                            let h = HANDLE(raw as *mut _);
                            loop {
                                let r = WaitForSingleObject(h, 500);
                                if r == WAIT_OBJECT_0 {
                                    let _ = CloseHandle(h);
                                    hook::debug_log("[main] quit requested — releasing the hook");
                                    hard_exit(0);
                                }
                                if SHUTDOWN.load(Ordering::Relaxed) {
                                    let _ = CloseHandle(h);
                                    return;
                                }
                                // WAIT_TIMEOUT or WAIT_FAILED — retry.
                            }
                        }
                    });
            }

            // Watch the config-changed event so the out-of-process prefs window
            // can push new settings to our live engine. The prefs subprocess
            // writes config.json then signals this event; we reload and apply.
            if let Some(evt) = shm::SharedState::create_config_changed_event() {
                let raw = evt.0 as usize;
                let _ = std::thread::Builder::new()
                    .name("clx-config-watch".into())
                    .spawn(move || {
                        use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
                        use windows::Win32::System::Threading::WaitForSingleObject;
                        unsafe {
                            let h = HANDLE(raw as *mut _);
                            loop {
                                let r = WaitForSingleObject(h, 500);
                                if r == WAIT_OBJECT_0 {
                                    let cfg = config_store::load();
                                    hook::engine().update_config(cfg.into_clx_config());
                                    show_clx_do(config_store::clx_do());
                                    hook::debug_log("[main] config reloaded from prefs subprocess");
                                }
                                if SHUTDOWN.load(Ordering::Relaxed) {
                                    let _ = CloseHandle(h);
                                    return;
                                }
                                // WAIT_TIMEOUT or WAIT_OBJECT_0 — loop again.
                            }
                        }
                    });
            }

            let prefs_item = MenuItemBuilder::with_id("prefs", "Preferences…").build(app)?;
            let agents_item = MenuItemBuilder::with_id("agents", "Connect an Agent…").build(app)?;
            let config_item =
                MenuItemBuilder::with_id("config_dir", "Open Config Folder…").build(app)?;
            let restart_item =
                MenuItemBuilder::with_id("restart", "Restart CapsLockX").build(app)?;
            let quit_item = MenuItemBuilder::with_id("quit", "Quit").build(app)?;
            let (title, works) = about_clx_do(clx_do());
            let clx_do_item = MenuItemBuilder::with_id("clx_do_off", title)
                .enabled(works)
                .build(app)?;
            let menu = MenuBuilder::new(app)
                .items(&[
                    &prefs_item,
                    &clx_do_item,
                    &agents_item,
                    &config_item,
                    &restart_item,
                    &quit_item,
                ])
                .build()?;
            let _ = CLX_DO_ITEM.set(clx_do_item);

            let icon = Image::from_bytes(ICON_OFF).expect("embedded ICO must be valid");
            TrayIconBuilder::with_id(TRAY_ID)
                .icon(icon)
                .tooltip(self_update::version_string())
                .menu(&menu)
                .on_menu_event(|app, event| {
                    // This closure fires from inside the framework's `extern
                    // "system"` WndProc; a panic here would unwind across that
                    // boundary and abort the process. Firewall it.
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        match event.id().as_ref() {
                            // Single code path: builds (with hide-on-close
                            // handler) or re-shows the prefs window.
                            "prefs" => PREFS.open(),
                            "agents" => AGENTS.open(),
                            "clx_do_off" => {
                                let saved = config_store::turn_off_clx_do(clx_do());
                                show_clx_do(config_store::clx_do());
                                if let Err(e) = saved {
                                    tell(format!(
                                        "clx-do is off only until CapsLockX restarts, because \
                                         the settings could not be saved: {e}"
                                    ));
                                }
                            }
                            "config_dir" => {
                                if let Some(dir) = config_store::config_path().parent() {
                                    let _ = std::fs::create_dir_all(dir);
                                    let _ = Command::new("explorer").arg(dir).spawn();
                                }
                            }
                            // Relaunch, then exit. Reuses the self-updater's
                            // spawn: the replacement must break away from any
                            // Job Object and inherit no console, or restarting
                            // from a terminal-launched clx takes the terminal
                            // down with it (see self_update's module docs).
                            "restart" => {
                                let exe = std::env::current_exe();
                                match exe {
                                    Ok(exe) => {
                                        let cwd =
                                            exe.parent().unwrap_or(Path::new(".")).to_path_buf();
                                        match self_update::spawn_detached(&exe, &cwd) {
                                            Ok(()) => app.exit(0),
                                            Err(e) => hook::crash_log_sync(&format!(
                                                "[tray] restart: spawn failed: {e}"
                                            )),
                                        }
                                    }
                                    Err(e) => hook::crash_log_sync(&format!(
                                        "[tray] restart: current_exe failed: {e}"
                                    )),
                                }
                            }
                            "quit" => app.exit(0),
                            _ => {}
                        }
                    }));
                    if r.is_err() {
                        hook::crash_log_sync("[PANIC] recovered in tray on_menu_event");
                    }
                })
                .build(app)?;
            show_clx_do(config_store::clx_do());
            // A program can have asked before there was an icon, and then that is nothing new.
            show_icon();
            // Tao registers keyboard raw input during runtime creation. Our
            // independent release receiver takes ownership only after that;
            // mouse registration and ordinary window messages stay with Tao.
            raw_input::start();
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_config,
            commands::set_config,
        ])
        .build(tauri::generate_context!())
        .expect("tauri build error")
        .run(|_app, event| {
            // Keep running when the prefs window is closed; only exit via app.exit().
            if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
                if code.is_none() {
                    api.prevent_exit();
                }
            }
        });

    // The AHK child is the one thing the kernel will not clean up for us: it is
    // a separate process and would be orphaned. Kill it before we go.
    if let Some(ref mut child) = ahk_child {
        eprintln!("[CLX] terminating AHK child");
        let _ = child.kill();
        let _ = child.wait();
    }

    // Deliberately not a return from `main` — see `hard_exit`.
    hard_exit(0);
}

/// Spawn AHK module loader (lightweight, Rust-first path).
///
/// 1. Run `Core\capslockx-ahkv1.exe Core\GenerateModuleRunner.ahk` and wait for it to finish
///    (generates `Core\CapsLockX-ModulesRunner.ahk` and `Core\CapsLockX-ModulesFunctions.ahk`).
/// 2. Spawn `Core\capslockx-ahkv1.exe Core\ModuleLoader.ahk` (stays running for modules).
fn spawn_ahk() -> Option<Child> {
    let exe = Path::new(r".\Core\capslockx-ahkv1.exe");
    let generator = Path::new(r".\Core\GenerateModuleRunner.ahk");
    let loader = Path::new(r".\Core\ModuleLoader.ahk");

    if !exe.exists() {
        eprintln!("[CLX] Core\\ahk.exe not found, AHK modules disabled");
        return None;
    }
    if !generator.exists() || !loader.exists() {
        eprintln!(
            "[CLX] GenerateModuleRunner.ahk or ModuleLoader.ahk not found, AHK modules disabled"
        );
        return None;
    }

    // Step 1: generate module runner/functions files (blocking).
    eprintln!("[CLX] running GenerateModuleRunner.ahk …");
    match Command::new(exe)
        .arg(r"Core\GenerateModuleRunner.ahk")
        .status()
    {
        Ok(status) => {
            if !status.success() {
                eprintln!("[CLX] GenerateModuleRunner exited with {status}");
            }
        }
        Err(e) => {
            eprintln!("[CLX] failed to run GenerateModuleRunner: {e}");
            return None;
        }
    }

    // Step 2: spawn the lightweight module loader (non-blocking).
    match Command::new(exe).arg(r"Core\ModuleLoader.ahk").spawn() {
        Ok(child) => {
            eprintln!("[CLX] spawned ModuleLoader (pid={})", child.id());
            Some(child)
        }
        Err(e) => {
            eprintln!("[CLX] failed to spawn ModuleLoader: {e}");
            None
        }
    }
}

/// Leave the process without going through `ExitProcess`.
///
/// Returning from `main`, `std::process::exit` and `app.exit` all funnel into
/// the CRT's exit path, which calls `ExitProcess`. That is documented to
/// terminate every other thread *"without regard to whether they are still
/// using resources"*, and then to run `DLL_PROCESS_DETACH` while holding the
/// loader lock. clx has around sixteen detached threads at that moment — the
/// Tauri UI thread, the hook ticker, seven `AccModel` tickers, the raw-input
/// receiver in `GetMessageW`, the virtual-desktop COM worker, the tray worker,
/// the debug logger — and most of them are inside user32 or win32k calls
/// (`SendInput`, `EnumWindows`, `GetMessageW`). Kill one of those while it
/// holds a user-mode window-manager lock and the exiting thread deadlocks with
/// the loader lock in its hand.
///
/// That is not a theoretical concern here: it is the "wedge" this project has
/// been chasing for weeks. The result is a process stuck *inside* termination —
/// one or two threads left in `Wait`/`UserRequest`, `ExitCode` already set, and
/// `TerminateProcess` returning `ERROR_ACCESS_DENIED` because termination has
/// already begun and cannot be restarted. Nothing in user mode can reap it, and
/// crucially **Windows never releases its `WH_KEYBOARD_LL` registration**, so
/// after a few restarts a freshly launched clx comes up with a hook that
/// receives nothing and a tray menu that does not open. Every symptom traces
/// back to this one exit.
///
/// `TerminateProcess` on our own process takes neither path: it does not notify
/// DLLs and does not touch the loader lock. Nothing here needs an orderly
/// teardown — there is no buffered state to flush, and the kernel reclaims the
/// hook, the windows, the raw-input registration and the shared memory for us.
/// So do the two things that actually matter to the *outside* world first, then
/// leave immediately.
pub fn hard_exit(code: u32) -> ! {
    SHUTDOWN.store(true, Ordering::Relaxed);
    hook::uninstall_hook();
    cursor_visibility::disable();
    output::release_held_buttons();
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        let _ = TerminateProcess(GetCurrentProcess(), code);
    }
    // TerminateProcess on self does not return, but the compiler wants a `!`.
    unreachable!("TerminateProcess(self) returned");
}

// ── Elevation helpers ────────────────────────────────────────────────────────

pub fn is_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut _ as *mut _),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        );
        let _ = windows::Win32::Foundation::CloseHandle(token);
        ok.is_ok() && elevation.TokenIsElevated != 0
    }
}

fn relaunch_elevated() {
    use windows::core::w;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let exe = std::env::current_exe().unwrap_or_default();
    let exe_w: Vec<u16> = exe
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let args: String = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    let args_w: Vec<u16> = args.encode_utf16().chain(std::iter::once(0)).collect();
    let dir = std::env::current_dir().unwrap_or_default();
    let dir_w: Vec<u16> = dir
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        use windows::core::PCWSTR;
        ShellExecuteW(
            None,
            w!("runas"),
            PCWSTR(exe_w.as_ptr()),
            PCWSTR(args_w.as_ptr()),
            PCWSTR(dir_w.as_ptr()),
            SW_SHOWNORMAL,
        );
    }
}
