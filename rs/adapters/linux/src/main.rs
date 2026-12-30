//! CapsLockX – Linux adapter entry point.
//!
//! Build (debug):   cargo build -p capslockx-linux
//! Build (release): cargo build -p capslockx-linux --release
//!
//! Requires membership in the `input` group:
//!   sudo usermod -aG input $USER
//!   # then log out and back in

#[cfg(target_os = "linux")]
mod hook;
#[cfg(target_os = "linux")]
mod key_map;
#[cfg(target_os = "linux")]
mod output;

#[cfg(target_os = "linux")]
fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        // Drive the clx that is already running, as `clx-do` does.
        Some("do") => std::process::exit(clx_ipc::cli("clx do", &args[2..])),
        Some("run") => std::process::exit(clx_ipc::cli_run("clx run", &args[2..])),
        Some("--help" | "-h" | "help") => {
            print!(
                "\
CapsLockX — keyboard productivity tool

USAGE:
  clx                         start CapsLockX
  clx --version

{}
",
                clx_ipc::ABOUT
            );
            return;
        }
        Some("--version" | "-V") => {
            println!("CapsLockX {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some(word) if !word.starts_with('-') => {
            eprintln!("clx: there is no `{word}`. `clx --help` lists what there is");
            std::process::exit(64);
        }
        _ => {}
    }

    eprintln!("[CLX] CapsLockX Linux adapter starting\u{2026}");

    // Create the uinput virtual device before starting any hook threads.
    output::init();

    // Enumerate physical keyboards, grab each one, start event threads.
    hook::install_hooks();

    capslockx_core::control::start(std::sync::Arc::new(output::LinuxPlatform::new()));

    eprintln!("[CLX] running \u{2013} hold CapsLock/Space to activate");
    eprintln!("[CLX] send SIGINT (Ctrl+C) to exit");

    // Block the main thread forever; hook threads keep the process alive.
    loop {
        std::thread::park();
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("[CLX] Error: This binary only runs on Linux.");
    std::process::exit(1);
}
