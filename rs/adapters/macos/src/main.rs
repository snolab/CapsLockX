//! CapsLockX – macOS adapter entry point.
//!
//! Build (debug):   cargo build -p capslockx-macos
//! Build (release): cargo build -p capslockx-macos --release
//!
//! Requires Accessibility permission:
//!   System Settings → Privacy & Security → Accessibility

#[cfg(target_os = "macos")]
mod agent_cmd;
#[cfg(target_os = "macos")]
mod audio_tap;
#[cfg(target_os = "macos")]
mod ax;
#[cfg(target_os = "macos")]
mod brainstorm_overlay;
#[cfg(target_os = "macos")]
mod capslock_remap;
#[cfg(target_os = "macos")]
mod config_store;
#[cfg(target_os = "macos")]
mod dark_mode;
#[cfg(target_os = "macos")]
mod frame;
#[cfg(target_os = "macos")]
mod hook;
#[cfg(target_os = "macos")]
mod key_map;
#[cfg(target_os = "macos")]
mod keyboard_layout_overlay;
#[cfg(target_os = "macos")]
mod launch_at_login;
#[cfg(target_os = "macos")]
mod mic_mode;
#[cfg(target_os = "macos")]
mod observe_cmd;
#[cfg(target_os = "macos")]
mod ocr_cmd;
#[cfg(target_os = "macos")]
mod output;
#[cfg(target_os = "macos")]
mod prefs;
#[cfg(target_os = "macos")]
mod permission;
#[cfg(target_os = "macos")]
mod screen_read;
#[cfg(target_os = "macos")]
mod setup;
#[cfg(target_os = "macos")]
mod spaces;
#[cfg(target_os = "macos")]
mod system_audio;
#[cfg(target_os = "macos")]
mod tray;
#[cfg(target_os = "macos")]
mod voice_capture;
#[cfg(target_os = "macos")]
mod voice_overlay;

#[cfg(target_os = "macos")]
fn main() {
    let args: Vec<String> = std::env::args().collect();

    match args.get(1).map(|s| s.as_str()) {
        Some("agent") => {
            agent_cmd::main(&args[2..]);
            return;
        }
        Some("dino") => {
            agent_cmd::main(&["dino".to_string()]);
            return;
        }
        // Run a plugin: spawn it and perform whatever effects it writes to
        // stdout. The same contract as on Windows — any program that can print a
        // line extends CLX, and CLX learns nothing about what it is for.
        //
        // This existed on Windows only, which quietly made every "plugin" a
        // Windows feature. A plugin like clx-genpw is platform-agnostic by
        // construction, so the host being platform-specific was the only thing
        // stopping it working here.
        Some("plugin") => {
            let argv: Vec<String> = args[2..].to_vec();
            let Some((command, rest)) = argv.split_first() else {
                eprintln!("usage: clx plugin <command> [args...]");
                std::process::exit(2);
            };
            let platform = output::MacPlatform::new();
            match capslockx_core::plugin::run(command, rest, &platform) {
                capslockx_core::plugin::Outcome::Exited(code) => std::process::exit(code),
                capslockx_core::plugin::Outcome::NotStarted(why) => {
                    eprintln!("clx plugin: {why}");
                    std::process::exit(127);
                }
            }
        }
        // Drive the clx that is already running. `clx-do` is the same thing in
        // a binary small enough to start instantly.
        Some("do") => std::process::exit(clx_ipc::cli("clx do", &args[2..])),
        Some("run") => std::process::exit(clx_ipc::cli_run("clx run", &args[2..])),
        Some("observe") => {
            observe_cmd::main(&args[2..].to_vec());
            return;
        }
        Some("ocr") => {
            ocr_cmd::main(&args[2..]);
            return;
        }
        Some("spaces") => {
            println!("{}", spaces::describe());
            return;
        }
        Some("--help") | Some("-h") | Some("help") => {
            println!("CapsLockX — keyboard productivity tool + LLM agent");
            println!();
            println!("USAGE:");
            println!("  clx                         Start CapsLockX (forks to background)");
            println!("  clx -f                      Start in foreground (blocks shell)");
            println!("  clx plugin <cmd> [args]     Run a plugin; perform the effects it prints");
            println!("  clx do 'k c-c' 'w 100ms'    Perform effects in the running clx (see: clx-do)");
            println!("  clx run <file>              Perform a file of effects in the running clx");
            println!("  clx agent --tree            Dump accessibility tree of frontmost app");
            println!("  clx agent --exec            Execute CLX commands from stdin");
            println!("  clx agent --prompt \"task\"    Run LLM agent to perform a task");
            println!("  clx agent \"task\"             Shorthand for --prompt");
            println!("  clx observe                  Capture screen + Gemini vision description");
            println!(
                "  clx observe --help           Show observe options
  clx ocr                      OCR full screen (Apple Vision, JSON output)
  clx ocr --region x,y,w,h    OCR a screen region
  clx ocr --text               Plain text output"
            );
            println!("  clx spaces                  Show the desktops as CapsLockX sees them");
            println!("  clx --help                  Show this help");
            println!();
            println!("CLX AGENT COMMANDS:");
            println!("  k a          tap key 'a'       m 400 300    move mouse");
            println!("  k c-c        Ctrl+C            m 400 300 c  move + click");
            println!("  k \"text\"     type string       w 200ms      wait 200ms");
            println!();
            println!("HOTKEYS (while CapsLock or Space held):");
            println!("  HJKL         cursor movement    WASD        mouse movement");
            println!("  B            brainstorm (AI)    M           agent (AI control)");
            println!("  V            voice input        1-9, 0      virtual desktops");
            return;
        }
        _ => {}
    }

    // --foreground / -f: run in foreground (block the shell).
    let foreground = args.iter().any(|a| a == "--foreground" || a == "-f");

    if !foreground {
        // Spawn a new process (not fork — fork + ObjC/AppKit = crash).
        // The new process runs with -f (foreground) so it doesn't re-spawn.
        let exe = std::env::current_exe().unwrap_or_else(|_| "clx".into());
        match std::process::Command::new(&exe)
            .arg("-f")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::inherit())
            .stderr(std::process::Stdio::inherit())
            .spawn()
        {
            Ok(child) => {
                eprintln!("[CLX] started (pid {})", child.id());
                return;
            }
            Err(e) => {
                eprintln!("[CLX] spawn failed ({}), running in foreground", e);
            }
        }
    }

    // Kill any existing clx daemon instance (deduplicate).
    // Match by executable path — works regardless of how clx was invoked.
    {
        let my_pid = std::process::id();
        let exe = std::env::current_exe().unwrap_or_default();
        let exe_str = exe.to_string_lossy();
        eprintln!("[CLX] dedup: my_pid={} exe={}", my_pid, exe_str);

        // Use pgrep to find processes with the same executable name.
        if let Ok(output) = std::process::Command::new("pgrep")
            .arg("-x")
            .arg("clx")
            .output()
        {
            let pids = String::from_utf8_lossy(&output.stdout);
            for line in pids.lines() {
                if let Ok(pid) = line.trim().parse::<u32>() {
                    if pid != my_pid {
                        eprintln!("[CLX] dedup: killing old instance pid={}", pid);
                        let _ = std::process::Command::new("kill")
                            .arg("-9")
                            .arg(pid.to_string())
                            .status();
                    }
                }
            }
        }
        // Kill other clx daemon instances by path+flag pattern.
        // Match only the actual foreground daemon (`clx -f` / `capslockx -f`), NOT the
        // bash watchdog wrapper (`bin/clx --watchdog`) whose cmdline also contains `/clx`.
        let _ = std::process::Command::new("sh")
            .args([
                "-c",
                &format!(
                    "pgrep -f '/clx -f|/capslockx -f' | grep -v {} | xargs kill -9 2>/dev/null",
                    my_pid
                ),
            ])
            .status();

        // Reap any orphan clx-prompt processes from previous (crashed) sessions.
        let _ = std::process::Command::new("sh")
            .args(["-c", "pkill -9 -f 'clx-prompt' 2>/dev/null"])
            .status();

        // Reap orphaned `otoji listen` backends from a previous clx instance.
        // With startup pre-warm they no longer get killed on clx exit (the
        // child outlives its parent's kill -9), so without this each restart
        // would leak another mic-open otoji process. The fresh instance
        // pre-warms its own.
        let _ = std::process::Command::new("sh")
            .args(["-c", "pkill -9 -f 'otoji listen' 2>/dev/null"])
            .status();
    }

    // Tee stderr to /tmp/clx-debug.log (truncated on each start) so the log
    // file is always populated regardless of how CLX was launched.
    {
        use std::os::unix::io::{AsRawFd, FromRawFd};
        extern "C" {
            fn dup(fd: i32) -> i32;
            fn dup2(old: i32, new: i32) -> i32;
            fn pipe(fds: *mut i32) -> i32;
            fn close(fd: i32) -> i32;
        }
        let log_path = "/tmp/clx-debug.log";
        if let Ok(log_file) = std::fs::File::create(log_path) {
            let stderr_fd = std::io::stderr().as_raw_fd();
            let orig_copy = unsafe { dup(stderr_fd) };
            let log_fd = log_file.as_raw_fd();
            let mut pipe_fds = [0i32; 2];
            if unsafe { pipe(pipe_fds.as_mut_ptr()) } == 0 {
                unsafe {
                    dup2(pipe_fds[1], stderr_fd);
                }
                unsafe {
                    close(pipe_fds[1]);
                }
                let reader_fd = pipe_fds[0];
                let log_fd_copy = unsafe { dup(log_fd) };
                std::thread::Builder::new()
                    .name("clx-log-tee".into())
                    .spawn(move || {
                        let mut reader = unsafe { std::fs::File::from_raw_fd(reader_fd) };
                        let mut orig_w = unsafe { std::fs::File::from_raw_fd(orig_copy) };
                        let mut log_w = unsafe { std::fs::File::from_raw_fd(log_fd_copy) };
                        let mut buf = [0u8; 4096];
                        loop {
                            use std::io::Read;
                            match reader.read(&mut buf) {
                                Ok(0) | Err(_) => break,
                                Ok(n) => {
                                    let _ = std::io::Write::write_all(&mut orig_w, &buf[..n]);
                                    let _ = std::io::Write::write_all(&mut log_w, &buf[..n]);
                                }
                            }
                        }
                    })
                    .ok();
            }
        }
    }

    // Install panic hook to log panic messages before abort.
    // IMPORTANT: Do NOT use eprintln! here — if stderr is a broken pipe,
    // eprintln! panics, causing a double-panic → abort with no diagnostics.
    std::panic::set_hook(Box::new(|info| {
        let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
            s.to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "unknown".to_string()
        };
        let loc = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_default();
        // Try stderr but ignore errors (broken pipe safe).
        let _ = std::io::Write::write_all(
            &mut std::io::stderr(),
            format!("[CLX] PANIC: {} at {}\n", msg, loc).as_bytes(),
        );
        // Also write to a crash file for post-mortem.
        let crash_path = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|p| p.join("tmp/last-panic.txt")));
        if let Some(p) = crash_path {
            let _ = std::fs::write(&p, format!("{} at {}\n", msg, loc));
        }
    }));

    eprintln!("[CLX] CapsLockX macOS adapter starting…");
    eprintln!("[CLX] running – hold CapsLock/Space to activate");
    eprintln!("[CLX] send SIGINT (Ctrl+C) or `pkill clx` to exit");

    // Disable physical CapsLock's AlphaShift toggle via hidutil. Engine still
    // sees CapsLock-down/up (the key is remapped to F18 and aliased back in
    // key_map.rs), but the OS no longer toggles its CapsLock state.
    // Gated on use_capslock so users who disable CapsLock as a trigger keep
    // their native CapsLock behaviour.
    if config_store::load().use_capslock {
        capslock_remap::apply();
    }

    // Install the menu bar icon and voice overlay class before entering the run loop.
    tray::setup_tray();
    voice_overlay::init_overlay();

    // NOTE: clx does NOT request microphone permission. The mic is owned by the
    // otoji subprocess (`otoji listen` opens the input device itself — see
    // voice_otoji.rs), so the Microphone TCC grant belongs to otoji, not clx.
    // Requesting it here would put clx in the Microphone privacy list too and
    // pop a redundant permission dialog. We still read the mic *mode* below
    // (a query-only system setting) for the tray label and Voice Isolation tip.

    // Prompt user to enable Voice Isolation if not active.
    mic_mode::ensure_voice_isolation();

    // A script can hold a mouse button, which would outlive clx. The one before
    // this may have ended by `kill -9`, for example a few lines up.
    output::release_stuck_buttons();
    // Not here on the main thread: at login the Dock may not answer yet.
    std::thread::spawn(spaces::end_leftover_drag);
    capslock_remap::install_cleanup_handlers();

    // Not `MacPlatform::new()`: that spawns warmers the engine already runs.
    capslockx_core::control::start(std::sync::Arc::new(output::MacPlatform));

    // Install CGEventTap and block on CFRunLoop.
    hook::install_and_run();
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("[CLX] Error: This binary only runs on macOS.");
    std::process::exit(1);
}
