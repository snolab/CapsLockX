//! Rendered either standalone or inside `clx.exe` as `clx prefs-window`.
//! Keeping it a library is what lets the portable build ship one executable.
//! clx-prefs (Slint) — CapsLockX preferences window.
//!
//! Native, fast-starting replacement for the WebView2/Tauri prefs window (which
//! pays a ~1-2s Chromium cold start on every open). Reads/writes the same
//! `%APPDATA%\CapsLockX\config.json` (macOS: ~/Library/... via dirs) as the rest
//! of CLX, preserving any fields it doesn't surface, and signals the running CLX
//! to hot-reload via the `CapsLockX_ConfigChanged` event (Windows).
//!
//! Argv: `clx-prefs-slint [version-footer-text]`

use std::path::PathBuf;

use serde_json::{json, Value};

pub mod agents;

slint::include_modules!();

fn config_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("CapsLockX")
        .join("config.json")
}

/// `Err` if there is a file that cannot be understood. That one must not be replaced: it has
/// everything the user has set, also the API keys.
fn read_config() -> Result<Value, String> {
    let text = match std::fs::read(config_path()) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(json!({})),
        Err(e) => return Err(format!("The settings file cannot be read: {e}")),
    };
    settings_in(&text)
}

fn settings_in(text: &[u8]) -> Result<Value, String> {
    if text.trim_ascii().is_empty() {
        return Ok(json!({}));
    }
    let why = match serde_json::from_slice::<Value>(text) {
        Ok(settings) if settings.is_object() => return Ok(settings),
        Ok(_) => "these are no settings".into(),
        Err(e) => e.to_string(),
    };
    Err(format!(
        "The settings file has a mistake in it, so nothing here is saved until you repair it \
         or move it away: {why}"
    ))
}

/// The settings, and why nothing can be saved, if so.
fn load_config() -> (Value, String) {
    match read_config() {
        Ok(settings) => (settings, String::new()),
        Err(why) => (json!({}), why),
    }
}

fn cfg_bool(v: &Value, k: &str, d: bool) -> bool {
    v.get(k).and_then(Value::as_bool).unwrap_or(d)
}
fn cfg_f32(v: &Value, k: &str, d: f32) -> f32 {
    v.get(k)
        .and_then(Value::as_f64)
        .map(|x| x as f32)
        .unwrap_or(d)
}

fn save_config(cfg: &Value) {
    let path = config_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(s) = serde_json::to_string_pretty(cfg) {
        // Beside it and then into its place, as the running CLX does it: that one can read
        // the file at any moment, and in half a file nothing is allowed.
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        let new = path.with_extension(format!("json.{}", std::process::id()));
        let moved = std::fs::write(&new, s).and_then(|()| std::fs::rename(&new, path));
        if let Err(e) = moved {
            eprintln!("clx-prefs: not saved: {e}");
            let _ = std::fs::remove_file(new);
        }
    }
    signal_config_changed();
}

/// What programs may do through clx-do, as `capslockx_core::access` names it.
const CLX_DO: [&str; 4] = [
    "clx_do_act",
    "clx_do_read",
    "clx_do_capture",
    "clx_do_whole_screen",
];

/// In the order of [`CLX_DO`].
fn switches(cfg: &Value) -> [bool; 4] {
    CLX_DO.map(|key| cfg_bool(cfg, key, false))
}

/// One of [`CLX_DO`]. Everything else in the file stays.
fn save_switch(key: &str, on: bool) {
    // Else the window says why nothing is saved.
    if let Ok(mut latest) = read_config() {
        latest[key] = json!(on);
        save_config(&latest);
    }
}

fn show_clx_do(win: &PrefsWindow, cfg: &Value) {
    let [act, read, capture, outside] = switches(cfg);
    win.set_clx_do_act(act);
    win.set_clx_do_read(read);
    win.set_clx_do_capture(capture);
    win.set_clx_do_whole_screen(outside);
}

/// Poke the running CLX to reload config.json live (matches
/// `SharedState::signal_config_changed` in the Windows adapter).
#[cfg(windows)]
fn signal_config_changed() {
    use windows::core::w;
    use windows::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE};
    unsafe {
        if let Ok(evt) = OpenEventW(EVENT_MODIFY_STATE, false, w!("CapsLockX_ConfigChanged")) {
            let _ = SetEvent(evt);
        }
    }
}
#[cfg(not(windows))]
fn signal_config_changed() {}

/// Exit this prefs process if the parent CLX (PID in `CLX_PARENT_PID`) exits, so
/// a prefs window can never orphan and linger when clx is killed / self-updates.
#[cfg(windows)]
fn exit_with_parent() {
    let Some(pid) = std::env::var("CLX_PARENT_PID")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
    else {
        return;
    };
    std::thread::spawn(move || unsafe {
        use windows::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
        use windows::Win32::System::Threading::{
            OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
        };
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            // Blocks until the parent process exits, then tears us down too.
            if WaitForSingleObject(h, u32::MAX) == WAIT_OBJECT_0 {
                std::process::exit(0);
            }
            let _ = CloseHandle(h);
        }
    });
}
#[cfg(not(windows))]
fn exit_with_parent() {}

/// Moves and shrinks the window of this thread, as soon as it shows, so that all of it is on its
/// screen and none below the taskbar. By itself Windows puts a new one anywhere.
fn fit_to_screen() {
    #[cfg(windows)]
    slint::Timer::single_shot(std::time::Duration::ZERO, || unsafe {
        use windows::Win32::Foundation::LPARAM;
        use windows::Win32::System::Threading::GetCurrentThreadId;
        use windows::Win32::UI::WindowsAndMessaging::EnumThreadWindows;
        let _ = EnumThreadWindows(GetCurrentThreadId(), Some(fit), LPARAM(0));
    });
}

#[cfg(windows)]
unsafe extern "system" fn fit(
    window: windows::Win32::Foundation::HWND,
    _: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::BOOL {
    use windows::Win32::Foundation::{RECT, TRUE};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowRect, IsWindowVisible, SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER,
    };
    let sides = |r: RECT| [r.left, r.top, r.right, r.bottom];
    let mut now = RECT::default();
    let mut screen = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
    if IsWindowVisible(window).as_bool()
        && GetWindowRect(window, &mut now).is_ok()
        && GetMonitorInfoW(monitor, &mut screen).as_bool()
    {
        let [left, top, right, bottom] = fitted(sides(now), sides(screen.rcWork));
        let how = SWP_NOZORDER | SWP_NOACTIVATE;
        let _ = SetWindowPos(window, None, left, top, right - left, bottom - top, how);
    }
    TRUE
}

/// The place nearest to `now` that is all within `room`: left, top, right and bottom.
#[cfg_attr(not(windows), allow(dead_code))]
fn fitted(now: [i32; 4], room: [i32; 4]) -> [i32; 4] {
    let along = |from: usize, to: usize| {
        let size = (now[to] - now[from]).min(room[to] - room[from]);
        let start = now[from].min(room[to] - size).max(room[from]);
        (start, start + size)
    };
    let ((left, right), (top, bottom)) = (along(0, 2), along(1, 3));
    [left, top, right, bottom]
}

pub fn run(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    exit_with_parent();

    // clx passes its own version line as argv[1] (it knows the crate version;
    // this binary only knows its own). Launched standalone, fall back to the
    // build date of the clx.exe we sit next to.
    let clx_exe = clx_exe_path();
    let version = args
        .first()
        .cloned()
        .unwrap_or_else(|| default_version_line(&clx_exe));

    let win = PrefsWindow::new()?;

    {
        let (c, problem) = load_config();
        win.set_problem(problem.into());
        win.set_use_capslock(cfg_bool(&c, "use_capslock", true));
        win.set_use_space(cfg_bool(&c, "use_space", true));
        win.set_use_insert(cfg_bool(&c, "use_insert", false));
        win.set_use_scroll_lock(cfg_bool(&c, "use_scroll_lock", false));
        win.set_use_ralt(cfg_bool(&c, "use_ralt", false));
        win.set_cursor_speed(cfg_f32(&c, "cursor_speed", 60.0));
        win.set_mouse_speed(cfg_f32(&c, "mouse_speed", 5900.0));
        win.set_scroll_speed(cfg_f32(&c, "scroll_speed", 1500.0));
        win.set_window_arrange_side_by_side(cfg_bool(&c, "window_arrange_side_by_side", false));
        show_clx_do(&win, &c);
    }

    // About: which build this is and where it lives, so it's obvious when prefs
    // is running next to a different clx.exe than the one you just built.
    win.set_version_text(version.into());
    win.set_about_source(format!("Installed as: {}", detect_source(&clx_exe)).into());
    win.set_about_exe(format!("Program: {}", clx_exe.display()).into());
    win.set_about_config(format!("Config: {}", config_path().display()).into());
    win.set_releases_url(RELEASES_URL.into());
    win.on_open_url(|url| open_in_shell(url.as_str()));
    win.on_open_config_folder(|| {
        if let Some(dir) = config_path().parent() {
            open_in_shell(&dir.to_string_lossy());
        }
    });

    // Launch at login is NOT part of config.json — the Task Scheduler entry is
    // the source of truth, so read it live and never persist a mirror flag.
    //
    // `is_enabled()` shells out to `schtasks /query` (~80-100 ms). Doing that
    // here, before `win.run()`, held the whole window back by that much on
    // every Space+, — so query it on a thread and let the checkbox catch up a
    // few frames after first paint.
    win.set_autostart_supported(cfg!(windows));
    win.set_autostart_hint(autostart_hint().into());
    {
        let win_weak = win.as_weak();
        std::thread::spawn(move || {
            let enabled = clx_autostart::is_enabled();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(w) = win_weak.upgrade() {
                    w.set_autostart(enabled);
                }
            });
        });
    }

    // Auto-apply on any change: fold the UI state back into the (preserved)
    // config object and write + signal.
    {
        let win_weak = win.as_weak();
        win.on_changed(move || {
            let Some(w) = win_weak.upgrade() else { return };
            // Else the window says why nothing is saved.
            let Ok(mut c) = read_config() else { return };
            c["use_capslock"] = json!(w.get_use_capslock());
            c["use_space"] = json!(w.get_use_space());
            c["use_insert"] = json!(w.get_use_insert());
            c["use_scroll_lock"] = json!(w.get_use_scroll_lock());
            c["use_ralt"] = json!(w.get_use_ralt());
            c["cursor_speed"] = json!(w.get_cursor_speed() as f64);
            c["mouse_speed"] = json!(w.get_mouse_speed() as f64);
            c["scroll_speed"] = json!(w.get_scroll_speed() as f64);
            c["window_arrange_side_by_side"] = json!(w.get_window_arrange_side_by_side());
            // What programs may do is saved below, each by itself, and stays here as the file
            // says it now. Else this would bring back what was turned off in the tray.
            save_config(&c);
        });
    }
    win.on_clx_do_toggled(|key, on| save_switch(&key, on));

    // Toggling autostart can raise a UAC prompt, so drive the checkbox from what
    // the system actually ends up as rather than from what was requested.
    {
        let win_weak = win.as_weak();
        win.on_autostart_toggled(move |want| {
            let actual = clx_autostart::set_enabled(want);
            if let Some(w) = win_weak.upgrade() {
                w.set_autostart(actual);
            }
        });
    }

    // Reflect CLX+Alt+C from the hook process while this window is open: that
    // gesture swaps the arrange mode and saves it, so a checkbox showing the old
    // value would be quietly lying. The same goes for what the tray menu turns off.
    // Polled rather than pushed because the writer is a different process and
    // config.json is the channel between them.
    //
    // Held in a binding that lives until `run` returns — a dropped `Timer` stops.
    let arrange_timer = slint::Timer::default();
    {
        let weak = win.as_weak();
        arrange_timer.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_millis(500),
            move || {
                if let Some(w) = weak.upgrade() {
                    let (latest, problem) = load_config();
                    let side_by_side = cfg_bool(&latest, "window_arrange_side_by_side", false);
                    w.set_window_arrange_side_by_side(side_by_side);
                    show_clx_do(&w, &latest);
                    w.set_problem(problem.into());
                }
            },
        );
    }

    fit_to_screen();
    win.run()?;
    Ok(())
}

/// Official repo, for the About section's "Releases…" button.
const RELEASES_URL: &str = "https://github.com/snolab/CapsLockX/releases";

/// The CapsLockX binary this prefs window belongs to — normally the clx.exe
/// sitting next to us. Falls back to our own path when there isn't one (running
/// straight out of `target/release`), so About always shows something real.
fn clx_exe_path() -> PathBuf {
    clx_autostart::target_exe()
        .unwrap_or_else(|_| std::env::current_exe().unwrap_or_else(|_| PathBuf::from("clx")))
}

/// Fallback headline when clx didn't pass a version line: no crate version is
/// available here, but the binary's mtime still identifies the build.
fn default_version_line(exe: &std::path::Path) -> String {
    match build_date(exe) {
        Some(d) => format!("CapsLockX · built {d}"),
        None => "CapsLockX".into(),
    }
}

/// Build date as "YYYY-MM-DD" from the executable's mtime (civil-from-days,
/// Howard Hinnant) — mirrors `prefs_version_line()` in the Windows adapter.
fn build_date(exe: &std::path::Path) -> Option<String> {
    let secs = std::fs::metadata(exe)
        .ok()?
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    let z = (secs / 86400) as i64 + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    Some(format!("{y:04}-{m:02}-{d:02}"))
}

/// Infer how this binary was installed from its path (same rules as the
/// Tauri prefs' `detect_source`; duplicated because that one lives in the
/// Windows adapter, which this cross-platform tool doesn't depend on).
fn detect_source(exe: &std::path::Path) -> String {
    let p = exe.to_string_lossy().to_lowercase().replace('\\', "/");
    if p.contains("/target/release/") || p.contains("/target/debug/") {
        return "git (dev build)".into();
    }
    if p.contains("/chocolatey/") {
        return "chocolatey".into();
    }
    if p.contains("/npm/") || p.contains("/node_modules/") {
        return "npm".into();
    }
    if exe
        .ancestors()
        .any(|a| a.join(".git").exists() || a.file_name().is_some_and(|n| n == "CapsLockX"))
    {
        return "git (source tree)".into();
    }
    "installed".into()
}

/// Hand a URL or folder path to the OS to open in the default app.
fn open_in_shell(target: &str) {
    #[cfg(windows)]
    let mut cmd = {
        // `start` is a cmd builtin; the empty "" is the window title, otherwise
        // cmd would swallow a quoted path as the title and open nothing.
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "start", "", target]);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg(target);
        c
    };
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(target);
        c
    };
    let _ = cmd.spawn();
}

/// Caption under the checkbox: which binary the logon task starts, so it's
/// obvious when prefs is running next to a different clx.exe than you expect.
fn autostart_hint() -> String {
    match clx_autostart::target_exe() {
        Ok(p) => format!(
            "Runs {} at logon, elevated. Task Scheduler entry: {}",
            p.display(),
            clx_autostart::TASK_NAME
        ),
        Err(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_stays_on_its_screen() {
        // To the right of the main one, and with a taskbar.
        let room = [1920, 0, 2944, 720];
        for (now, wanted) in [
            ([2000, 40, 2900, 600], [2000, 40, 2900, 600]),
            ([2083, 156, 2725, 908], [2083, 0, 2725, 720]),
            ([2400, 300, 3300, 900], [2044, 120, 2944, 720]),
            ([1900, -20, 3000, 500], [1920, 0, 2944, 520]),
        ] {
            assert_eq!(fitted(now, room), wanted, "{now:?}");
        }
    }

    #[test]
    fn a_file_with_a_mistake_is_not_replaced() {
        for nothing_yet in ["", " \r\n", "{}"] {
            assert_eq!(settings_in(nothing_yet.as_bytes()), Ok(json!({})));
        }
        let kept = settings_in(br#"{"gemini_api_key":"abc","x":[1]}"#).unwrap();
        assert_eq!(kept["gemini_api_key"], "abc");
        for damaged in ["{\"a\":1,}", "{\"a\":1", "[1]", "\u{feff}{}"] {
            assert!(settings_in(damaged.as_bytes()).is_err(), "{damaged}");
        }
    }
}
