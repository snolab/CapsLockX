/// Voice backend using `otoji listen --plain [--aec]` as an external subprocess.
///
/// Otoji opens the microphone itself (VoiceProcessingIO with AEC, or cpal) and
/// runs SenseVoice in its own process (~340 MB), keeping the CLX process
/// lightweight. CLX only drives push-to-talk via otoji's control socket; it no
/// longer captures audio or pipes a WAV to otoji's stdin.
///
/// JSON-line AsrEvents from otoji stdout are parsed and forwarded to the
/// platform overlay + cursor input.
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use super::otoji_files;
use crate::platform::Platform;

/// Tray icon state — one byte per state, sent over Unix datagram socket
/// to `otoji-tray` with sub-millisecond latency. Maps directly to a PNG
/// asset variant (`tray-icon-<name>.png`).
#[repr(u8)]
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TrayState {
    Idle = 0,         // listen stopped → tray-icon-off
    Starting = 1,     // mic opening → tray-icon-starting (dimmed)
    ListenSilent = 2, // ready, VAD=off → tray-icon (default)
    ListenVoice = 3,  // VAD=on (voice) → tray-icon-voice (dot UR)
    Decoding = 4,     // ASR running → tray-icon-processing (ring UR)
    Polishing = 5,    // polish LLM in flight → tray-icon-polish
    Saved = 6,        // segment just written → tray-icon-saved (✓ flash)
}

/// Fire-and-forget: send a single byte to otoji-tray's datagram socket so
/// the tray icon flips state with ~microsecond latency. Silently ignored
/// if the tray isn't running. Mirrors the path computation in
/// `otoji::notes::data_dir()`.
pub fn notify_tray(state: TrayState) {
    #[cfg(unix)]
    {
        use std::os::unix::net::UnixDatagram;
        let path = otoji_data_dir().join(".tray.sock");
        let Ok(sock) = UnixDatagram::unbound() else {
            return;
        };
        let byte: [u8; 1] = [state as u8];
        let _ = sock.send_to(&byte, &path);
    }
    #[cfg(not(unix))]
    let _ = state;
}

/// Where otoji keeps the recordings, their texts and its settings.
pub fn otoji_data_dir() -> std::path::PathBuf {
    if let Ok(custom) = std::env::var("OTOJI_DATA_DIR") {
        return std::path::PathBuf::from(custom);
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return std::path::PathBuf::from(home).join("Library/Application Support/otoji");
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return std::path::PathBuf::from(appdata).join("otoji");
        }
    }
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        return std::path::PathBuf::from(xdg).join("otoji");
    }
    if let Some(home) = std::env::var_os("HOME") {
        return std::path::PathBuf::from(home).join(".local/share/otoji");
    }
    std::path::PathBuf::from(".")
}

/// Parsed subset of otoji's AsrEvent (serde tag="type", rename_all="snake_case").
#[derive(Debug)]
enum AsrEvent {
    Partial { text: String },
    Final { text: String },
    Status { message: String },
    Error { message: String },
    PttPartial { text: String },
    PttFinal { text: String },
    PttUpgrade { text: String },
    PttTranslated { text: String, lang: String },
    Vad { active: bool },
    Decode { ms: u64 },
    Open,
    Other,
}

fn parse_event(line: &str) -> AsrEvent {
    let event: serde_json::Value = serde_json::from_str(line).unwrap_or_default();
    let get = |key: &str| event[key].as_str().unwrap_or_default().to_string();
    match get("type").as_str() {
        "partial" => AsrEvent::Partial { text: get("text") },
        "final" => AsrEvent::Final { text: get("text") },
        "status" => AsrEvent::Status {
            message: get("message"),
        },
        "error" => AsrEvent::Error {
            message: get("message"),
        },
        "ptt_partial" => AsrEvent::PttPartial { text: get("text") },
        "ptt_final" => AsrEvent::PttFinal { text: get("text") },
        "ptt_upgrade" => AsrEvent::PttUpgrade { text: get("text") },
        "ptt_translated" => AsrEvent::PttTranslated {
            text: get("text"),
            lang: get("lang"),
        },
        "vad" => AsrEvent::Vad {
            active: event["speech"] == true,
        },
        "decode" => AsrEvent::Decode {
            ms: event["ms"].as_u64().unwrap_or_default(),
        },
        "open" => AsrEvent::Open,
        _ => AsrEvent::Other,
    }
}

/// What clx starts the tray with. `--no-listen`: it must not open a microphone of its own.
/// By the mark, which the tray ignores, clx knows later that it may quit this one.
const TRAY_ARGS: [&str; 2] = ["--no-listen", TRAY_MARK];
const TRAY_MARK: &str = "--started-by-clx";

/// Held while the tray is being started or quit, so that voice never ends up without one.
static TRAY: Mutex<()> = Mutex::new(());

/// Spawn `otoji-tray` once (detached) if not already running. Best-effort.
/// The tray is a separate binary that owns the macOS menu bar item and
/// reads `notes.jsonl` independently — its lifecycle is not tied to the
/// listen child, so a sensevoice crash here doesn't take it down.
/// Takes some tenths of a second. `otoji` is the program that clx uses.
pub fn ensure_tray_running(otoji: &Path) {
    if spawn_disabled() {
        return;
    }
    let _turn = TRAY.lock().unwrap_or_else(|e| e.into_inner());
    if !trays().is_empty() {
        return;
    }
    let Some(program) = tray_program(otoji) else {
        return;
    };
    if program.is_dir() {
        let _ = Command::new("open")
            .arg("-g")
            .arg(program)
            .arg("--args")
            .args(TRAY_ARGS)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        return;
    }
    let tray = Command::new(program)
        .args(TRAY_ARGS)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if let Ok(mut tray) = tray {
        // Until somebody waits for it, a child that has ended still counts as running.
        std::thread::spawn(move || tray.wait());
    }
}

/// The tray of otoji, a separate program that is not everywhere where otoji is. `otoji` is the
/// one that clx uses.
///
/// The app bundle comes first — only that has Contents/Resources with the calligraphy
/// tray-icon PNGs next to the binary. The legacy `otoji-tray` falls back to the mic.fill SF
/// Symbol because NSBundle.mainBundle.resourcePath doesn't reach the bundle assets.
pub fn tray_program(otoji: &Path) -> Option<PathBuf> {
    let mut places = Vec::new();
    if cfg!(target_os = "macos") {
        let home = dirs::home_dir().unwrap_or_default();
        places.extend([
            "/Applications/otoji.app".into(),
            home.join("Applications/otoji.app"),
        ]);
    }
    // Alongside the real `otoji` binary (resolve symlinks first).
    let real = std::fs::canonicalize(otoji).unwrap_or_else(|_| otoji.into());
    places.push(real.with_file_name("otoji-tray"));
    let path = std::env::var_os("PATH").unwrap_or_default();
    places.extend(std::env::split_paths(&path).map(|folder| folder.join("otoji-tray")));
    places.into_iter().find(|place| place.exists())
}

/// Tests start no real programs and end none.
pub fn spawn_disabled() -> bool {
    cfg!(test) || std::env::var_os("CLX_DISABLE_OTOJI_SPAWN").is_some()
}

fn pgrep(args: &[&str]) -> Vec<i32> {
    let found = Command::new("pgrep")
        .args(args)
        .stderr(Stdio::null())
        .output();
    let found = found.map(|out| String::from_utf8_lossy(&out.stdout).into_owned());
    let pids = found.unwrap_or_default();
    pids.lines()
        .filter_map(|pid| pid.trim().parse().ok())
        .collect()
}

/// The trays that run, whoever started them. The bare name `otoji` is not enough, because
/// `otoji listen` and `otoji kws` have it too. But up to October 2026 the tray in `otoji.app`
/// had that name.
fn trays() -> Vec<i32> {
    let mut trays = pgrep(&["-x", "otoji-tray"]);
    trays.extend(pgrep(&[
        "-f",
        r"\.app/Contents/MacOS/otoji( --no-listen.*)?$",
    ]));
    trays
}

pub fn tray_pid() -> Option<i32> {
    trays().first().copied()
}

/// Quit the tray that clx started, because voice is not in use. The next Space+V starts it
/// again. A tray that the user or a LaunchAgent has started stays, and so does ours with
/// `CLX_KEEP_OTOJI_TRAY=1`.
///
/// False while the tray itself is in use, so ask again later. `idle` is asked last, right
/// before the tray is quit.
pub fn stop_tray_if_idle(idle: impl Fn() -> bool, has_window: impl Fn(i32) -> bool) -> bool {
    let keep = std::env::var("CLX_KEEP_OTOJI_TRAY");
    let keep = keep.is_ok_and(|v| matches!(v.as_str(), "1" | "true" | "on"));
    if keep || spawn_disabled() {
        return true;
    }
    let _turn = TRAY.lock().unwrap_or_else(|e| e.into_inner());
    // An editor can have the mark in its arguments too, so it has to be in both lists.
    let marked = pgrep(&["-f", "--", TRAY_MARK]);
    // Only the menu of the tray can stop an `otoji listen` that it has started.
    let busy = || !pgrep(&["-f", "^[^ ]*/?otoji listen( |$)"]).is_empty() || is_downloading();
    let Some(trays) = idle_trays(trays(), &marked, busy, has_window) else {
        return false;
    };
    #[cfg(unix)]
    if !trays.is_empty() && idle() {
        eprintln!("[CLX] voice: idle, quitting the otoji tray {trays:?}");
        let is_there = |pid: &i32| unsafe { libc::kill(*pid, 0) } == 0;
        for pid in &trays {
            unsafe { libc::kill(*pid, libc::SIGTERM) };
        }
        for _ in 0..50 {
            if !trays.iter().any(is_there) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
    #[cfg(not(unix))]
    let _ = (trays, idle);
    true
}

/// Of these trays the ones that clx may quit now, that is its own. None while one is in use.
fn idle_trays(
    trays: Vec<i32>,
    marked: &[i32],
    busy: impl Fn() -> bool,
    has_window: impl Fn(i32) -> bool,
) -> Option<Vec<i32>> {
    let ours: Vec<i32> = trays
        .into_iter()
        .filter(|pid| marked.contains(pid))
        .collect();
    let in_use = !ours.is_empty() && (busy() || ours.iter().any(|pid| has_window(*pid)));
    (!in_use).then_some(ours)
}

/// Whether a model is being downloaded or unpacked. The tray does that, also without a
/// window, and begins from the start again if it is quit.
fn is_downloading() -> bool {
    let files = std::fs::read_dir(otoji_files::models());
    let is_in_work = |file: std::fs::DirEntry| {
        let changed = file.metadata().and_then(|about| about.modified());
        let age = changed.ok().and_then(|at| at.elapsed().ok());
        let path = file.path();
        let kind = path.extension().and_then(|kind| kind.to_str());
        matches!(kind, Some("partial" | "bz2")) && age.is_some_and(|age| age.as_secs() < 300)
    };
    files.into_iter().flatten().flatten().any(is_in_work)
}

/// Whether to pre-warm otoji at startup (spawn early in standby so the first
/// PTT is instant). Default OFF: pre-warm holds the mic open from launch, which
/// lights the macOS recording indicator the whole time clx runs — recording
/// should only happen during actual PTT use. Opt in with `CLX_PTT_PREWARM=1`.
pub fn prewarm_enabled() -> bool {
    matches!(
        std::env::var("CLX_PTT_PREWARM").ok().as_deref(),
        Some("1") | Some("true") | Some("on")
    )
}

/// The language model that otoji improves the text of push-to-talk with, for `--ptt-polish`.
/// `CLX_PTT_POLISH_PROVIDER` is set from the preferences. None: the text stays as it was heard.
fn polish_provider() -> Option<String> {
    let provider = std::env::var("CLX_PTT_POLISH_PROVIDER").unwrap_or_else(|_| "openai".into());
    let off = ["", "none", "off", "raw", "disabled", "false"];
    (!off.contains(&provider.trim().to_ascii_lowercase().as_str())).then_some(provider)
}

/// Whether that language model is set up, so that something can come of it.
pub fn has_polisher() -> bool {
    let is_set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    polish_provider().is_some_and(|provider| is_set_up(&provider, is_set))
}

/// "openai" is any server that speaks like OpenAI. Without a setting, otoji asks Ollama on this
/// computer, but names no model, and gets nothing but an error.
fn is_set_up(provider: &str, is_set: impl Fn(&str) -> bool) -> bool {
    const OPENAI: [&str; 3] = [
        "OTOJI_POLISH_MODEL",
        "OTOJI_POLISH_BASE_URL",
        "OTOJI_POLISH_API_KEY",
    ];
    let (gemini, anthropic) = (is_set("GEMINI_API_KEY"), is_set("ANTHROPIC_API_KEY"));
    let openai = OPENAI.into_iter().any(is_set);
    match provider {
        "gemini" => gemini,
        "anthropic" => anthropic,
        "openai" => openai,
        _ => gemini || anthropic || openai,
    }
}

/// Resolve the whisper.cpp ggml model used for the PTT upgrade pass.
/// `CLX_PTT_WHISPER_MODEL` overrides (set it empty to disable); otherwise auto-
/// detect the Homebrew whisper.cpp turbo model. Returns `None` (feature off) if
/// nothing usable is found.
fn resolve_whisper_upgrade_model() -> Option<String> {
    if let Ok(m) = std::env::var("CLX_PTT_WHISPER_MODEL") {
        let m = m.trim().to_string();
        return if m.is_empty() { None } else { Some(m) };
    }
    const DEFAULT_MODEL: &str = "/opt/homebrew/share/whisper-cpp/ggml-large-v3-turbo-q5_0.bin";
    if std::path::Path::new(DEFAULT_MODEL).exists() {
        Some(DEFAULT_MODEL.to_string())
    } else {
        None
    }
}

/// Empty if a program has ended in order, or because somebody has asked it to.
fn failure(status: std::process::ExitStatus) -> String {
    #[cfg(unix)]
    if std::os::unix::process::ExitStatusExt::signal(&status) == Some(libc::SIGTERM) {
        return String::new();
    }
    match status.success() {
        true => String::new(),
        false => status.to_string(),
    }
}

/// What the one who has started otoji has to know about it.
pub enum News {
    /// It listens and takes commands.
    Ready,
    /// The microphone gives only zeros. It does so as long as clx has no permission for it.
    Silence,
    /// After `Silence`, somebody speaks.
    Speech,
    /// It has ended, and not because of `stop`. `why` is empty if somebody else has asked it to.
    Ended { was_ready: bool, why: String },
}

/// Ends a program that listens when clx is gone, also after a crash: else the program goes on
/// and keeps the microphone open.
pub(super) struct EndWithClx {
    /// A shell that waits for the end of its input. Only clx has the other end of that and
    /// writes nothing, so what comes is the end of clx.
    shell: Option<Child>,
}

impl EndWithClx {
    pub fn new(program: &Child) -> Self {
        let mut shell = Command::new("/bin/sh");
        shell
            .args(["-c", "read -r _; kill \"$0\"", &program.id().to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let shell = cfg!(unix).then(|| shell.spawn().ok()).flatten();
        Self { shell }
    }
}

impl Drop for EndWithClx {
    /// The program has ended, or clx sees to that itself.
    fn drop(&mut self) {
        if let Some(shell) = &mut self.shell {
            let _ = shell.kill();
            let _ = shell.wait();
        }
    }
}

pub struct OtojiBackend {
    child: Arc<Mutex<Option<(Child, EndWithClx)>>>,
    reader_stop: Arc<AtomicBool>,
    /// TCP control socket address (used on Windows instead of Unix signals).
    control_addr: Arc<Mutex<Option<String>>>,
    /// The last news was `Silence`.
    deaf: Arc<AtomicBool>,
    /// The otoji that was started last can send a better text after a `ptt_final`.
    pub(super) improves: AtomicBool,
}

impl OtojiBackend {
    pub fn new() -> Self {
        Self {
            child: Arc::new(Mutex::new(None)),
            reader_stop: Arc::new(AtomicBool::new(false)),
            control_addr: Arc::new(Mutex::new(None)),
            deaf: Arc::new(AtomicBool::new(false)),
            improves: AtomicBool::new(false),
        }
    }

    /// Get the PID of the running otoji subprocess (for signal sending).
    pub fn pid(&self) -> Option<u32> {
        self.child.lock().unwrap().as_ref().map(|(c, _)| c.id())
    }

    /// Get the control socket address (for TCP-based PTT control on Windows).
    pub fn control_addr(&self) -> Option<String> {
        self.control_addr.lock().unwrap().clone()
    }

    /// Send a control command to the otoji control socket.
    /// Addr is a Unix socket path (macOS/Linux) or host:port (Windows/TCP).
    pub fn send_control(&self, cmd: &str) -> bool {
        use std::io::Write;
        let Some(addr) = self.control_addr() else {
            return false;
        };
        let msg = format!("{}\n", cmd);
        #[cfg(unix)]
        if addr.starts_with('/') || addr.starts_with('.') {
            use std::os::unix::net::UnixStream;
            return match UnixStream::connect(&addr) {
                Ok(mut s) => s.write_all(msg.as_bytes()).is_ok(),
                Err(e) => {
                    eprintln!("[CLX] voice-otoji: control connect failed: {}", e);
                    false
                }
            };
        }
        // TCP fallback (Windows or host:port addr)
        let socket_addr: std::net::SocketAddr = match addr.parse() {
            Ok(a) => a,
            Err(e) => {
                eprintln!(
                    "[CLX] voice-otoji: invalid control address '{}': {}",
                    addr, e
                );
                return false;
            }
        };
        match std::net::TcpStream::connect_timeout(
            &socket_addr,
            std::time::Duration::from_millis(500),
        ) {
            Ok(mut s) => s.write_all(msg.as_bytes()).is_ok(),
            Err(e) => {
                eprintln!("[CLX] voice-otoji: control connect failed: {}", e);
                false
            }
        }
    }

    /// Start `otoji listen` unless it runs. `tell` is called on the thread that reads from it.
    pub fn start(
        &self,
        program: &Path,
        platform: Arc<dyn Platform>,
        ptt: Option<Arc<super::voice_ptt::PttSession>>,
        aec_enabled: bool,
        tell: impl Fn(News) + Send + 'static,
    ) -> Result<(), String> {
        // Refuse to spawn real subprocesses under `cargo test` or when
        // explicitly disabled. Without this, tests that touch VoiceModule
        // would fork dozens of `otoji listen` (and the tray) processes
        // that survive the test binary, polluting the user's session.
        if spawn_disabled() {
            return Err("this is a test".into());
        }

        let mut guard = self.child.lock().unwrap();
        if guard.is_some() {
            if !self.deaf.load(Ordering::Relaxed) {
                return Ok(()); // reuse warm instance
            }
            // The permission can have come since. Only a new otoji is sure to have it.
            drop(guard);
            self.stop();
            guard = self.child.lock().unwrap();
        }

        // Let otoji open the mic itself (`otoji listen --plain [--aec]`) instead
        // of clx capturing audio and piping a WAV to otoji's stdin. With --aec
        // otoji uses VoiceProcessingIO (echo cancellation); without it, cpal.
        // macOS asks the user on behalf of clx, with the text in the Info.plist of clx.
        let mut cmd = Command::new(program);
        #[cfg(unix)]
        {
            // Under this name it is looked for here, in main.rs and in the overlay.
            use std::os::unix::process::CommandExt;
            cmd.arg0("otoji");
        }
        let ctx_path = super::voice_ptt::ptt_context_file_path();
        let mut args: Vec<String> = vec![
            "listen".into(),
            "--plain".into(),
            // Gemini handles multilingual (en/zh/ja) — "auto" would pick Piper
            // which is English-only and mangles CJK text.
            "--ptt-tts".into(),
            "gemini".into(),
            "--ptt-context-file".into(),
            ctx_path,
        ];

        match polish_provider() {
            Some(provider) => args.extend(["--ptt-polish".into(), provider]),
            None => eprintln!("[CLX] voice-otoji: PTT polish disabled"),
        }
        // Translation (Phase 1: env-driven).
        // CLX_TRANSLATE_TO: target language BCP-47 code (e.g. "en"). Empty = off.
        // CLX_TRANSLATE_TTS_SOURCE: "original" or "translated" (default original).
        if let Ok(to) = std::env::var("CLX_TRANSLATE_TO") {
            if !to.is_empty() {
                args.push("--ptt-translate-to".into());
                args.push(to);
            }
        }
        if let Ok(src) = std::env::var("CLX_TRANSLATE_TTS_SOURCE") {
            if !src.is_empty() {
                args.push("--ptt-tts-source".into());
                args.push(src);
            }
        }

        // Echo cancellation: otoji opens the mic via VoiceProcessingIO when
        // --aec is set, otherwise via cpal. macOS-only flag (otoji ignores it
        // elsewhere and falls back to cpal).
        if aec_enabled {
            args.push("--aec".into());
        }

        // Use a Unix socket for PTT control on macOS/Linux (more reliable than
        // SIGUSR1, which otoji 0.1.10 doesn't handle on all platforms).
        // On Windows, use a TCP port instead (Unix sockets need Windows 1803+).
        #[cfg(unix)]
        let control_addr = {
            let path = format!("/tmp/otoji-clx-{}.sock", std::process::id());
            args.push("--ptt-control-socket".into());
            args.push(path.clone());
            path
        };
        #[cfg(target_os = "windows")]
        let control_addr = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").ok();
            let port = listener
                .as_ref()
                .map(|l| l.local_addr().unwrap().port())
                .unwrap_or(18080);
            drop(listener);
            let addr = format!("127.0.0.1:{}", port);
            args.push("--ptt-control-socket".into());
            args.push(addr.clone());
            addr
        };

        cmd.args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::null()) // otoji opens the mic itself; no audio piped in
            .envs(otoji_files::NO_REBUILD); // it would break the pipes
        if let Some(model) = otoji_files::other_model() {
            cmd.env("OTOJI_SENSEVOICE_DIR", model);
        }

        // PTT whisper upgrade: SenseVoice streams live, then on release otoji
        // re-transcribes the held segment with whisper.cpp and rewrites the text
        // (more accurate, esp. English). Pass the ggml model path through to
        // otoji; it falls back to the raw SenseVoice text if anything fails.
        // Override with CLX_PTT_WHISPER_MODEL; otherwise auto-detect the common
        // Homebrew whisper.cpp turbo model. Empty/missing → feature off.
        let whisper = resolve_whisper_upgrade_model();
        let improves = whisper.is_some() || has_polisher();
        self.improves.store(improves, Ordering::Relaxed);
        if let Some(model) = whisper {
            cmd.env("OTOJI_PTT_WHISPER_MODEL", model);
        }

        // In standby, otoji writes down only what is said while V is held. Else it does so
        // with all that it hears, and keeps it, also after V is up. The live subtitles need
        // that, and ask for it with RESUME.
        cmd.env("OTOJI_START_STANDBY", "1");

        // On Windows, prevent a visible CMD window from flashing.
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }

        // NOTE: process_group(0) was disabled — it may interfere with signal
        // delivery from parent to child on macOS. We kill otoji explicitly
        // via its PID instead of the process group.

        let child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("[CLX] voice-otoji: failed to spawn otoji: {}", e);
                return Err(e.to_string());
            }
        };

        let child_pid = child.id();
        eprintln!("[CLX] voice-otoji: started otoji pid={}", child_pid);

        *self.control_addr.lock().unwrap() = Some(control_addr);
        eprintln!("[CLX] voice-otoji: control socket ready");

        let mut child = child;
        let stdout = child.stdout.take().expect("otoji stdout");
        let stderr = child.stderr.take().expect("otoji stderr");

        let stop = Arc::clone(&self.reader_stop);
        stop.store(false, Ordering::Relaxed);

        // Clone ptt for the reader thread.
        let ptt_for_reader = ptt.clone();

        self.deaf.store(false, Ordering::Relaxed);
        let deaf = Arc::clone(&self.deaf);
        let why = Arc::new(Mutex::new(String::new()));

        // Stderr reader — forward otoji logs to CLX stderr
        std::thread::Builder::new()
            .name("otoji-stderr".into())
            .spawn({
                let stop = Arc::clone(&stop);
                let why = Arc::clone(&why);
                move || {
                    let reader = BufReader::new(stderr);
                    let mut before = String::new();
                    for line in reader.lines() {
                        if stop.load(Ordering::Relaxed) {
                            break;
                        }
                        if let Ok(line) = line {
                            eprintln!("[otoji] {}", line);
                            // `Error: VPIO mic`, then `Caused by:`, then the cause.
                            if line.starts_with("Error: ") || before == "Caused by:" {
                                *why.lock().unwrap() = line.trim().to_string();
                            }
                            before = line;
                        }
                    }
                }
            })
            .ok();

        // Stdout reader — parse AsrEvents
        let child_arc_for_reader = Arc::clone(&self.child);
        let control_addr_for_reader = Arc::clone(&self.control_addr);
        let reader_pid = child_pid;
        std::thread::Builder::new()
            .name("otoji-reader".into())
            .spawn({
                let stop = Arc::clone(&stop);
                let ptt = ptt_for_reader;
                let child_arc = child_arc_for_reader;
                let control_addr = control_addr_for_reader;
                move || {
                    let reader = BufReader::new(stdout);
                    let mut was_ready = false;
                    let speech = || {
                        if deaf.swap(false, Ordering::Relaxed) {
                            tell(News::Speech);
                        }
                    };
                    // Track the most recent PTT original text so that when a
                    // `ptt_translated` event arrives we can render both lines
                    // in the voice overlay. Updated on ptt_final/ptt_upgrade.
                    let mut last_ptt_original = String::new();

                    for line in reader.lines() {
                        if stop.load(Ordering::Relaxed) { break; }
                        let line = match line {
                            Ok(l) => l,
                            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                            Err(e) => {
                                eprintln!("[CLX] voice-otoji: reader error: {e}");
                                break;
                            }
                        };

                        match parse_event(&line) {
                            AsrEvent::Partial { text } => {
                                speech();
                                platform.update_voice_subtitle(&text);
                                // Note-mode tray: ASR is mid-decode.
                                if ptt.is_none() {
                                    notify_tray(TrayState::Decoding);
                                }
                            }
                            AsrEvent::Final { text } => {
                                platform.update_voice_subtitle(&text);

                                // Note-mode tray: segment landed in notes —
                                // flash "saved" then return to listening.
                                // (Final events come from continuous-listen
                                // mode by definition; PTT segments arrive as
                                // PttFinal in a different branch.)
                                if ptt.is_none() {
                                    notify_tray(TrayState::Saved);
                                    std::thread::Builder::new()
                                        .name("tray-saved-flash".into())
                                        .spawn(|| {
                                            std::thread::sleep(std::time::Duration::from_millis(300));
                                            notify_tray(TrayState::ListenSilent);
                                        })
                                        .ok();
                                }

                                // Note-mode translation (independent from PTT).
                                // Runs whenever Final arrives — Final is the
                                // continuous-listen event by construction, so
                                // we don't need to check for ptt presence
                                // (PttSession is always Some in the current
                                // architecture; the historic is_none() guard
                                // suppressed this branch entirely).
                                if let Ok(target) = std::env::var("CLX_NOTE_TRANSLATE_TO") {
                                    if !target.is_empty() && !text.trim().is_empty() {
                                        eprintln!("[CLX] note-translate: spawning for {} chars → {}", text.chars().count(), target);
                                        let platform_tr = std::sync::Arc::clone(&platform);
                                        let original = text.clone();
                                        std::thread::Builder::new()
                                            .name("note-translate".into())
                                            .spawn(move || {
                                                if let Some(tr) = translate_simple(&original, &target) {
                                                    // Skip the bottom-lane update when the
                                                    // translation collapses to the source
                                                    // (already in target language) — adding
                                                    // a duplicate row carries no info and
                                                    // wastes space.
                                                    if tr != original {
                                                        eprintln!("[CLX] note-translate: → {} chars", tr.chars().count());
                                                        platform_tr.update_voice_subtitle_translation(&tr);
                                                    } else {
                                                        eprintln!("[CLX] note-translate: same as source, not updating bottom lane");
                                                    }
                                                }
                                            })
                                            .ok();
                                    }
                                }
                            }
                            AsrEvent::PttPartial { text } => {
                                speech();
                                if let Some(ref p) = ptt {
                                    p.on_ptt_partial(&text);
                                }
                            }
                            AsrEvent::PttFinal { text } => {
                                last_ptt_original = text.clone();
                                // An empty one would only erase a message.
                                if !text.is_empty() {
                                    platform.update_voice_subtitle(&text);
                                }
                                // Force VAD off in the overlay — otoji stops
                                // receiving PCM after PTT release, so it can
                                // never observe the silence transition itself
                                // and would leave VAD stuck on.
                                super::wake_word::note_vad(false);
                                platform.update_voice_overlay(&[], false, &[], false);
                                if let Some(ref p) = ptt {
                                    p.on_ptt_final(&text);
                                }
                            }
                            AsrEvent::PttUpgrade { text } => {
                                last_ptt_original = text.clone();
                                platform.update_voice_subtitle(&text);
                                if let Some(ref p) = ptt {
                                    p.on_ptt_upgrade(&text);
                                }
                            }
                            AsrEvent::PttTranslated { text, lang } => {
                                // Translation goes into its own sticky lane
                                // — partial/final updates don't clear it,
                                // so the user can keep reading while the
                                // next utterance starts streaming on top.
                                if !text.trim().is_empty() && text != last_ptt_original {
                                    platform.update_voice_subtitle_translation(&text);
                                }
                                if let Some(ref p) = ptt {
                                    p.on_ptt_translated(&text, &lang);
                                }
                            }
                            AsrEvent::Vad { active } => {
                                eprintln!("[CLX] otoji-reader: vad active={active}");
                                if active {
                                    speech();
                                }
                                // Forward to the wake-word release watchdog
                                // regardless of which mode is active —
                                // it polls these globals to decide when to
                                // auto-release a wake-triggered PTT segment.
                                super::wake_word::note_vad(active);
                                // Mirror VAD into the voice overlay so the
                                // mic-row indicator reflects speech state.
                                // Without this, the overlay's mic_vad sticks
                                // at whatever value was last pushed — which
                                // looked like "VAD always on" to the user.
                                platform.update_voice_overlay(&[], active, &[], false);
                                if let Some(ref p) = ptt {
                                    p.on_vad(active);
                                } else {
                                    // Note-mode tray: VAD on/off swaps icon
                                    // between voice (●) and silent.
                                    notify_tray(if active {
                                        TrayState::ListenVoice
                                    } else {
                                        TrayState::ListenSilent
                                    });
                                }
                            }
                            AsrEvent::Decode { ms } => {
                                if let Some(ref p) = ptt {
                                    p.on_decode(std::time::Duration::from_millis(ms));
                                }
                            }
                            AsrEvent::Open => {
                                eprintln!("[CLX] voice-otoji: open — control socket ready");
                                was_ready = true;
                                platform.update_voice_subtitle("Listening…");
                                // otoji's control socket is now bound. If PTT was
                                // pressed before the socket was ready, send it now.
                                if let Some(ref p) = ptt {
                                    // otoji owns the mic now; its "open" event is
                                    // our signal that capture is live (previously
                                    // flagged by clx's own mic callback via feed()).
                                    p.set_mic_ready();
                                    p.on_otoji_open();
                                }
                                tell(News::Ready);
                                if ptt.is_none() {
                                    notify_tray(TrayState::ListenSilent);
                                }
                            }
                            AsrEvent::Status { message } => {
                                eprintln!("[CLX] otoji-status: {}", message);
                                if message.contains("all-zero samples") {
                                    deaf.store(true, Ordering::Relaxed);
                                    tell(News::Silence);
                                }
                            }
                            AsrEvent::Error { message } => {
                                eprintln!("[CLX] voice-otoji: error: {}", message);
                                platform.update_voice_subtitle(&format!("ERR: {}", message));
                                *why.lock().unwrap() = message;
                            }
                            AsrEvent::Other => {}
                        }
                    }
                    eprintln!("[CLX] voice-otoji: reader thread exited");
                    // Auto-recovery: only act on the generation we read for.
                    // A newer start() may have replaced the slot, so check the
                    // PID before clearing — otherwise we'd orphan a live child.
                    let mut guard = child_arc.lock().unwrap();
                    let same_generation = guard.as_ref().map(|(c, _)| c.id()) == Some(reader_pid);
                    if same_generation {
                        // Take + wait reaps the zombie on Unix and frees fds.
                        let status = guard.take().map(|(mut child, _)| child.wait());
                        *control_addr.lock().unwrap() = None;
                        drop(guard);
                        // What it has said last can still be on its way.
                        std::thread::sleep(std::time::Duration::from_millis(100));
                        let mut why = std::mem::take(&mut *why.lock().unwrap());
                        if let (Some(Ok(status)), true) = (status, why.is_empty()) {
                            why = failure(status);
                        }
                        tell(News::Ended { was_ready, why });
                    }
                }
            })
            .ok();

        let end = EndWithClx::new(&child);
        *guard = Some((child, end));
        Ok(())
    }

    /// Stop the otoji subprocess and all its children.
    pub fn stop(&self) {
        self.reader_stop.store(true, Ordering::Relaxed);
        let mut guard = self.child.lock().unwrap();
        if let Some((ref mut child, _)) = *guard {
            let pid = child.id();
            eprintln!("[CLX] voice-otoji: stopping otoji pid={}", pid);
            #[cfg(unix)]
            {
                extern "C" {
                    fn kill(pid: i32, sig: i32) -> i32;
                }
                // Kill specific PID (no longer use process group since we removed
                // cmd.process_group(0) — a negative pid would now target a wrong group).
                unsafe {
                    kill(pid as i32, 15); // SIGTERM
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
                unsafe {
                    kill(pid as i32, 9); // SIGKILL
                }
            }
            #[cfg(not(unix))]
            {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
        *guard = None;
        *self.control_addr.lock().unwrap() = None;
    }

    /// Whether it runs, and is of use.
    pub fn is_running(&self) -> bool {
        self.child.lock().unwrap().is_some() && !self.deaf.load(Ordering::Relaxed)
    }

    /// Take another program for otoji, and listen for the commands to it at `control_addr`.
    #[cfg(test)]
    pub fn pretend(&self, child: Child, control_addr: String) {
        let end = EndWithClx::new(&child);
        *self.child.lock().unwrap() = Some((child, end));
        *self.control_addr.lock().unwrap() = Some(control_addr);
    }
}

impl Drop for OtojiBackend {
    fn drop(&mut self) {
        self.stop();
    }
}

/// One-shot blocking translation. Walks a fallback chain so a single
/// provider failing (Ollama OOM, cloud rate-limit, network blip, etc.)
/// degrades to the next provider instead of dropping the translation.
/// Returns `None` only when EVERY provider in the chain fails — at that
/// point the overlay keeps the previous sticky translation rather than
/// surfacing an error.
fn translate_simple(text: &str, target_lang: &str) -> Option<String> {
    use crate::llm_client::{stream_chat, LlmConfig, Message};
    let chain = build_translate_chain();
    if chain.is_empty() {
        eprintln!("[CLX] note-translate: chain empty (no keys, no local LLM)");
        return None;
    }
    let sys = format!(
        "You are a translation function. Translate the user's text into {target_lang}. \
         Output ONLY the translated sentence, no explanation, no quotes, no prefix. \
         If the input is already in {target_lang}, output it unchanged."
    );
    let msgs = vec![
        Message {
            role: "system".into(),
            content: sys,
        },
        Message {
            role: "user".into(),
            content: text.to_string(),
        },
    ];
    for (label, cfg) in chain {
        // Provider may be cooling off after a recent failure — skip silently.
        if provider_in_cooldown(&label) {
            eprintln!("[CLX] note-translate: skip {label} (cooldown)");
            continue;
        }
        let mut buf = String::new();
        match stream_chat(&cfg, &msgs, &mut |t| buf.push_str(t)) {
            Ok(_) => {
                let tr = buf.trim().to_string();
                if !tr.is_empty() {
                    eprintln!(
                        "[CLX] note-translate: {label} OK ({} chars)",
                        tr.chars().count()
                    );
                    return Some(tr);
                }
                eprintln!("[CLX] note-translate: {label} returned empty, trying next");
            }
            Err(e) => {
                eprintln!("[CLX] note-translate: {label} error: {e}");
                mark_provider_failed(&label);
            }
        }
    }
    None
}

/// Build the (label, LlmConfig) chain to try in order. Honors the user's
/// override (CLX_NOTE_TRANSLATE_PROVIDER) but ALWAYS appends remaining
/// providers as fallback so memory-pressure / rate-limit failures are
/// transparently recovered.
fn build_translate_chain() -> Vec<(String, crate::llm_client::LlmConfig)> {
    use crate::llm_client::LlmConfig;
    let model_pref = std::env::var("CLX_NOTE_TRANSLATE_MODEL").unwrap_or_default();
    let preferred = std::env::var("CLX_NOTE_TRANSLATE_PROVIDER").unwrap_or_default();

    // Source list: every provider with a usable credential / endpoint.
    let mut sources: Vec<(&'static str, String, String)> = Vec::new();
    if let Ok(k) = std::env::var("GEMINI_API_KEY") {
        if !k.is_empty() {
            sources.push(("gemini", k, model_pref.clone()));
        }
    }
    if let Ok(k) = std::env::var("OPENAI_API_KEY") {
        if !k.is_empty() {
            sources.push(("openai", k, model_pref.clone()));
        }
    }
    if let Ok(k) = std::env::var("ANTHROPIC_API_KEY") {
        if !k.is_empty() {
            sources.push(("anthropic", k, model_pref.clone()));
        }
    }
    // Local always available as the last-resort try (llm_client probes
    // localhost:8321 then localhost:11434; failure is just an Err).
    sources.push(("ollama", "ollama".into(), model_pref.clone()));

    // Reorder: user-preferred provider first.
    if !preferred.is_empty() {
        if let Some(idx) = sources
            .iter()
            .position(|(name, _, _)| name.eq_ignore_ascii_case(&preferred))
        {
            let pick = sources.remove(idx);
            sources.insert(0, pick);
        }
    }

    sources
        .into_iter()
        .map(|(name, key, model)| {
            (
                name.to_string(),
                LlmConfig::from_key_and_model(&key, &model),
            )
        })
        .collect()
}

// ── Per-provider cooldown ───────────────────────────────────────────────
//
// When a provider returns an error (Ollama OOM is the common case here)
// stop hitting it for COOLDOWN_SECS so each subsequent translate doesn't
// pay the same load-failure latency. After cooldown expires we try again.

const COOLDOWN_SECS: u64 = 60;

static FAILED_AT: once_cell::sync::Lazy<
    std::sync::Mutex<std::collections::HashMap<String, std::time::Instant>>,
> = once_cell::sync::Lazy::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

fn mark_provider_failed(label: &str) {
    let mut m = FAILED_AT.lock().unwrap();
    m.insert(label.to_string(), std::time::Instant::now());
}

fn provider_in_cooldown(label: &str) -> bool {
    let m = FAILED_AT.lock().unwrap();
    match m.get(label) {
        Some(t) => t.elapsed().as_secs() < COOLDOWN_SECS,
        None => false,
    }
}

/// Legacy single-pick (kept for callers outside translate_simple). The
/// active translate path now uses `build_translate_chain` for fallback.
#[allow(dead_code)]
/// Pick LLM (key, model) for note-mode translation.
///
/// Priority:
///   1. `CLX_NOTE_TRANSLATE_PROVIDER=ollama` → force local (key="ollama")
///   2. `CLX_NOTE_TRANSLATE_MODEL=<name>` → use that model with auto-detect
///   3. First cloud key in env (Gemini > OpenAI > Anthropic)
///   4. Fallback to local Ollama / MLX (key="ollama" → llm_client probes
///      localhost:8321 then localhost:11434)
///
/// Returning ("ollama", "") trips `LlmConfig::from_key_and_model`'s Ollama
/// branch, which discovers an installed model automatically.
fn pick_best_key() -> (String, String) {
    let model_pref = std::env::var("CLX_NOTE_TRANSLATE_MODEL").unwrap_or_default();
    let provider = std::env::var("CLX_NOTE_TRANSLATE_PROVIDER").unwrap_or_default();
    if provider.eq_ignore_ascii_case("ollama") || provider.eq_ignore_ascii_case("local") {
        return ("ollama".into(), model_pref);
    }
    for var in &["GEMINI_API_KEY", "OPENAI_API_KEY", "ANTHROPIC_API_KEY"] {
        if let Ok(k) = std::env::var(var) {
            if !k.is_empty() {
                return (k, model_pref.clone());
            }
        }
    }
    // No cloud key — try local. llm_client's Ollama branch returns Err if
    // neither MLX nor Ollama is reachable, surfacing as a clean translate
    // failure (overlay falls back to original-only).
    ("ollama".into(), model_pref)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_tray_of_clx_is_quit_and_not_while_it_is_in_use() {
        let (mine, of_the_user) = (7, 8);
        let quits = |trays: &[i32], busy: bool, window: Option<i32>| {
            idle_trays(trays.to_vec(), &[mine], || busy, |pid| Some(pid) == window)
        };
        assert_eq!(quits(&[mine], false, None), Some(vec![mine]));
        assert_eq!(quits(&[of_the_user], false, None), Some(vec![]));
        assert_eq!(
            quits(&[mine], true, None),
            None,
            "it listens or loads a model"
        );
        assert_eq!(quits(&[mine], false, Some(mine)), None, "a window is open");
        // What the user does with a tray of their own is no reason to ask again.
        assert_eq!(quits(&[of_the_user], true, Some(of_the_user)), Some(vec![]));
    }

    #[test]
    fn parse_partial() {
        let line = r#"{"type":"partial","seg_id":0,"text":"hello"}"#;
        match parse_event(line) {
            AsrEvent::Partial { text } => assert_eq!(text, "hello"),
            other => panic!("expected Partial, got {:?}", other),
        }
    }

    #[test]
    fn parse_final() {
        let line = r#"{"type":"final","seg_id":1,"text":"hello world","words":[]}"#;
        match parse_event(line) {
            AsrEvent::Final { text } => assert_eq!(text, "hello world"),
            other => panic!("expected Final, got {:?}", other),
        }
    }

    #[test]
    fn parse_status() {
        let line = r#"{"type":"status","message":"loading model..."}"#;
        match parse_event(line) {
            AsrEvent::Status { message } => assert_eq!(message, "loading model..."),
            other => panic!("expected Status, got {:?}", other),
        }
    }

    #[test]
    fn parse_decode() {
        match parse_event(r#"{"type":"decode","ms":1500}"#) {
            AsrEvent::Decode { ms } => assert_eq!(ms, 1500),
            other => panic!("expected Decode, got {:?}", other),
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_listens_ends_with_clx_and_only_then() {
        let listen = || Command::new("/bin/sleep").arg("60").spawn().unwrap();
        let (mut one, mut other) = (listen(), listen());
        let mut end = EndWithClx::new(&one);
        drop(EndWithClx::new(&other));
        // When clx ends, so does everything that it holds.
        drop(end.shell.as_mut().unwrap().stdin.take());
        assert!(!one.wait().unwrap().success());
        assert!(other.try_wait().unwrap().is_none(), "clx is still there");
        let _ = (other.kill(), other.wait());
    }

    #[test]
    fn a_language_model_counts_only_when_it_is_set_up() {
        let set_up = |provider: &str, set: &[&str]| is_set_up(provider, |name| set.contains(&name));
        // The default of the preferences.
        assert!(!set_up("openai", &[]));
        assert!(!set_up("openai", &["GEMINI_API_KEY"]));
        assert!(set_up("openai", &["OTOJI_POLISH_MODEL"]));
        assert!(set_up("openai", &["OTOJI_POLISH_BASE_URL"]));
        assert!(!set_up("gemini", &["OTOJI_POLISH_MODEL"]));
        assert!(set_up("gemini", &["GEMINI_API_KEY"]));
        assert!(set_up("anthropic", &["ANTHROPIC_API_KEY"]));
        assert!(!set_up("auto", &[]));
        assert!(set_up("auto", &["ANTHROPIC_API_KEY"]));
    }

    #[test]
    fn parse_text_with_quotes_and_line_breaks() {
        let line = r#"{"type":"ptt_final","text":"a \"b\"\nc \\ d \u6c34"}"#;
        match parse_event(line) {
            AsrEvent::PttFinal { text } => assert_eq!(text, "a \"b\"\nc \\ d 水"),
            other => panic!("expected PttFinal, got {:?}", other),
        }
    }

    #[test]
    fn parse_vad_and_noise() {
        let is_speech = |line| matches!(parse_event(line), AsrEvent::Vad { active: true });
        assert!(is_speech(r#"{"type":"vad","speech":true}"#));
        assert!(!is_speech(r#"{"type":"vad","speech":false}"#));
        assert!(matches!(parse_event("not JSON"), AsrEvent::Other));
        assert!(matches!(parse_event(""), AsrEvent::Other));
    }
}
