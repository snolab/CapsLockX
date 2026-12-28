/// Voice backend using `otoji listen --plain [--aec]` as an external subprocess.
///
/// Otoji opens the microphone itself (VoiceProcessingIO with AEC, or cpal) and
/// runs SenseVoice in its own process (~500 MB), keeping the CLX process
/// lightweight. CLX only drives push-to-talk via otoji's control socket; it no
/// longer captures audio or pipes a WAV to otoji's stdin.
///
/// JSON-line AsrEvents from otoji stdout are parsed and forwarded to the
/// platform overlay + cursor input.
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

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

fn otoji_data_dir() -> std::path::PathBuf {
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
    Open,
    Other,
}

fn parse_event(line: &str) -> AsrEvent {
    // Minimal JSON parsing without pulling in serde for core.
    let line = line.trim();
    let get = |key: &str| -> Option<String> {
        let needle = format!("\"{}\":\"", key);
        let start = line.find(&needle)? + needle.len();
        let end = line[start..].find('"')? + start;
        Some(
            line[start..end]
                .replace("\\n", "\n")
                .replace("\\\"", "\"")
                .replace("\\\\", "\\"),
        )
    };
    let ty = match get("type") {
        Some(t) => t,
        None => return AsrEvent::Other,
    };
    match ty.as_str() {
        "partial" => AsrEvent::Partial {
            text: get("text").unwrap_or_default(),
        },
        "final" => AsrEvent::Final {
            text: get("text").unwrap_or_default(),
        },
        "status" => AsrEvent::Status {
            message: get("message").unwrap_or_default(),
        },
        "error" => AsrEvent::Error {
            message: get("message").unwrap_or_default(),
        },
        "ptt_partial" => AsrEvent::PttPartial {
            text: get("text").unwrap_or_default(),
        },
        "ptt_final" => AsrEvent::PttFinal {
            text: get("text").unwrap_or_default(),
        },
        "ptt_upgrade" => AsrEvent::PttUpgrade {
            text: get("text").unwrap_or_default(),
        },
        "ptt_translated" => AsrEvent::PttTranslated {
            text: get("text").unwrap_or_default(),
            lang: get("lang").unwrap_or_default(),
        },
        "vad" => {
            let active = line.contains("\"active\":true");
            AsrEvent::Vad { active }
        }
        "open" => AsrEvent::Open,
        _ => AsrEvent::Other,
    }
}

/// Write a streaming WAV header (16 kHz, mono, 16-bit PCM, unknown length).
fn write_wav_header(w: &mut impl Write) -> std::io::Result<()> {
    let sample_rate: u32 = 16000;
    let channels: u16 = 1;
    let bits_per_sample: u16 = 16;
    let byte_rate = sample_rate * (channels as u32) * (bits_per_sample as u32) / 8;
    let block_align = channels * bits_per_sample / 8;

    w.write_all(b"RIFF")?;
    w.write_all(&0xFFFFFFFEu32.to_le_bytes())?; // streaming: large even size
    w.write_all(b"WAVE")?;

    // fmt chunk
    w.write_all(b"fmt ")?;
    w.write_all(&16u32.to_le_bytes())?; // chunk size
    w.write_all(&1u16.to_le_bytes())?; // PCM format
    w.write_all(&channels.to_le_bytes())?;
    w.write_all(&sample_rate.to_le_bytes())?;
    w.write_all(&byte_rate.to_le_bytes())?;
    w.write_all(&block_align.to_le_bytes())?;
    w.write_all(&bits_per_sample.to_le_bytes())?;

    // data chunk — use a large even value for streaming (must be multiple of
    // block_align=2 so WAV parsers don't reject it).
    w.write_all(b"data")?;
    w.write_all(&0xFFFFFFFEu32.to_le_bytes())?;
    w.flush()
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
/// Takes some tenths of a second.
pub fn ensure_tray_running() {
    if spawn_disabled() {
        return;
    }
    let _turn = TRAY.lock().unwrap_or_else(|e| e.into_inner());
    if !trays().is_empty() {
        return;
    }
    // Prefer launching the .app bundle — only that has Contents/Resources
    // with the calligraphy tray-icon PNGs next to the binary. The legacy
    // `otoji-tray` on PATH falls back to the mic.fill SF Symbol because
    // NSBundle.mainBundle.resourcePath doesn't reach the bundle assets.
    #[cfg(target_os = "macos")]
    {
        let app_paths = [
            "/Applications/otoji.app",
            &format!(
                "{}/Applications/otoji.app",
                std::env::var("HOME").unwrap_or_default()
            ),
        ];
        for app in app_paths {
            if std::path::Path::new(app).exists() {
                let _ = Command::new("open")
                    .args(["-g", app, "--args"])
                    .args(TRAY_ARGS)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
                return;
            }
        }
    }
    // Look for `otoji-tray` alongside the real `otoji` binary (resolve symlinks first).
    let sibling = Command::new("which")
        .arg("otoji")
        .output()
        .ok()
        .and_then(|o| {
            let p = std::path::PathBuf::from(String::from_utf8_lossy(&o.stdout).trim().to_string());
            // Resolve symlink so we find the real install directory.
            let real = std::fs::canonicalize(&p).unwrap_or(p);
            let candidate = real.parent()?.join("otoji-tray");
            if candidate.exists() {
                Some(candidate)
            } else {
                None
            }
        });

    let tray_bin: std::ffi::OsString = if let Some(p) = sibling {
        p.into()
    } else {
        "otoji-tray".into()
    };

    let tray = Command::new(&tray_bin)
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

/// Tests start no real programs and end none.
fn spawn_disabled() -> bool {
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
    let home = || std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let cache = std::env::var_os("OTOJI_CACHE_DIR").map(Into::into);
    let files = std::fs::read_dir(cache.unwrap_or_else(|| home().join(".cache/otoji")));
    let is_in_work = |file: std::fs::DirEntry| {
        let changed = file.metadata().and_then(|about| about.modified());
        let age = changed.ok().and_then(|at| at.elapsed().ok());
        let path = file.path();
        let kind = path.extension().and_then(|kind| kind.to_str());
        matches!(kind, Some("partial" | "bz2")) && age.is_some_and(|age| age.as_secs() < 300)
    };
    files.into_iter().flatten().flatten().any(is_in_work)
}

/// Resolve the `otoji` executable via PATH, following symlinks so the result
/// points at the real binary (e.g. a dev rebuild behind a Homebrew symlink).
fn otoji_binary_path() -> Option<std::path::PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join("otoji");
        if candidate.is_file() {
            return std::fs::canonicalize(&candidate).ok().or(Some(candidate));
        }
    }
    None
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

/// Fingerprint the on-disk `otoji` binary as `(mtime_secs, size)`. Two spawns
/// of the same binary share a fingerprint; a rebuild changes it. `None` if the
/// binary can't be located or stat'd.
fn otoji_binary_fingerprint() -> Option<(u64, u64)> {
    let meta = std::fs::metadata(otoji_binary_path()?).ok()?;
    let mtime = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some((mtime, meta.len()))
}

pub struct OtojiBackend {
    child: Arc<Mutex<Option<Child>>>,
    reader_stop: Arc<AtomicBool>,
    /// TCP control socket address (used on Windows instead of Unix signals).
    control_addr: Arc<Mutex<Option<String>>>,
    /// (mtime_secs, size) of the `otoji` binary captured when the live child
    /// was spawned. Used to detect a rebuilt binary so the warm pool restarts
    /// otoji instead of pinning a stale process. `None` until first spawn.
    spawned_binary_fp: Arc<Mutex<Option<(u64, u64)>>>,
}

impl OtojiBackend {
    pub fn new() -> Self {
        Self {
            child: Arc::new(Mutex::new(None)),
            reader_stop: Arc::new(AtomicBool::new(false)),
            control_addr: Arc::new(Mutex::new(None)),
            spawned_binary_fp: Arc::new(Mutex::new(None)),
        }
    }

    /// Get the PID of the running otoji subprocess (for signal sending).
    pub fn pid(&self) -> Option<u32> {
        self.child.lock().unwrap().as_ref().map(|c| c.id())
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

    /// Check if `otoji` binary is available on PATH.
    /// Uses `which` instead of running the binary to avoid hanging on broken builds.
    pub fn is_available() -> bool {
        Command::new("which")
            .arg("otoji")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    /// Start otoji listen subprocess with stdin audio piping. Returns true if started.
    pub fn start(
        &self,
        platform: Arc<dyn Platform>,
        input_active: Arc<AtomicBool>,
        typed_text: Arc<Mutex<String>>,
        ptt: Option<Arc<super::voice_ptt::PttSession>>,
        aec_enabled: bool,
        stt_engine: String,
        whisper_model_path: String,
        whisper_language: String,
    ) -> bool {
        // Refuse to spawn real subprocesses under `cargo test` or when
        // explicitly disabled. Without this, tests that touch VoiceModule
        // would fork dozens of `otoji listen` (and the tray) processes
        // that survive the test binary, polluting the user's session.
        if spawn_disabled() {
            return false;
        }

        let mut guard = self.child.lock().unwrap();
        if guard.is_some() {
            // A warm instance is alive — reuse it, UNLESS the on-disk `otoji`
            // binary has been rebuilt since we spawned it (a dev rebuild). The
            // warm pool would otherwise pin the stale binary indefinitely, so
            // restart to pick up the new one. If we can't fingerprint either
            // side, keep the warm instance (don't churn on transient stat fail).
            let outdated = matches!(
                (*self.spawned_binary_fp.lock().unwrap(), otoji_binary_fingerprint()),
                (Some(spawned), Some(current)) if current != spawned
            );
            if !outdated {
                return true; // reuse warm instance
            }
            eprintln!("[CLX] voice-otoji: otoji binary changed on disk → restarting to use the rebuilt version");
            drop(guard);
            self.stop();
            guard = self.child.lock().unwrap();
        }

        // Let otoji open the mic itself (`otoji listen --plain [--aec]`) instead
        // of clx capturing audio and piping a WAV to otoji's stdin. With --aec
        // otoji uses VoiceProcessingIO (echo cancellation); without it, cpal.
        // NOTE: otoji must hold its own microphone TCC grant for this to work.
        let mut cmd = Command::new("otoji");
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

        // PTT polish provider. A value of none/off/raw/disabled/"" omits the
        // flag entirely, so otoji returns the raw SenseVoice transcript with no
        // LLM post-processing. Otherwise the "openai" route goes through
        // OpenAiPolisher (OTOJI_POLISH_BASE_URL / _API_KEY / _MODEL env vars;
        // default = Cloudflare Workers AI, falling back to Gemini via the
        // "auto" chain in resolve_polisher).
        let polish_provider =
            std::env::var("CLX_PTT_POLISH_PROVIDER").unwrap_or_else(|_| "openai".into());
        let polish_disabled = matches!(
            polish_provider.trim().to_ascii_lowercase().as_str(),
            "" | "none" | "off" | "raw" | "disabled" | "false"
        );
        if !polish_disabled {
            args.push("--ptt-polish".into());
            args.push(polish_provider);
        } else {
            eprintln!(
                "[CLX] voice-otoji: PTT polish disabled (provider='{}')",
                polish_provider
            );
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
            .env("OTOJI_RELAUNCHED", "1")
            .env("OTOJI_REBUILDING", "1"); // prevent auto-rebuild + exec which breaks pipes

        // PTT whisper upgrade: SenseVoice streams live, then on release otoji
        // re-transcribes the held segment with whisper.cpp and rewrites the text
        // (more accurate, esp. English). Pass the ggml model path through to
        // otoji; it falls back to the raw SenseVoice text if anything fails.
        // Override with CLX_PTT_WHISPER_MODEL; otherwise auto-detect the common
        // Homebrew whisper.cpp turbo model. Empty/missing → feature off.
        if let Some(model) = resolve_whisper_upgrade_model() {
            cmd.env("OTOJI_PTT_WHISPER_MODEL", model);
        }

        // Pre-warm: start otoji in standby so it loads the model + opens the mic
        // immediately but suppresses the ambient VAD path until the first PTT
        // (instant) or note-mode RESUME. Avoids recording everything while idle.
        if prewarm_enabled() {
            cmd.env("OTOJI_START_STANDBY", "1");
        }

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
                return false;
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

        // Whisper-upgrade buffer: previously populated by clx's own mic capture.
        // Now that otoji owns the mic, clx no longer sees the raw PCM, so this
        // stays empty and the whisper-upgrade path in the reader is inert. The
        // sherpa/sensevoice default is unaffected (otoji transcribes natively).
        let ptt_audio_buf: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));

        // Clone ptt for the reader thread.
        let ptt_for_reader = ptt.clone();

        // mic is owned by otoji now — clx no longer spawns a capture thread.
        // `platform` is retained in the signature for API stability but unused.
        let _ = &platform;

        // Stderr reader — forward otoji logs to CLX stderr
        std::thread::Builder::new()
            .name("otoji-stderr".into())
            .spawn({
                let stop = Arc::clone(&stop);
                move || {
                    let reader = BufReader::new(stderr);
                    for line in reader.lines() {
                        if stop.load(Ordering::Relaxed) {
                            break;
                        }
                        if let Ok(line) = line {
                            eprintln!("[otoji] {}", line);
                        }
                    }
                }
            })
            .ok();

        // Stdout reader — parse AsrEvents
        let ptt_audio_buf_for_reader = Arc::clone(&ptt_audio_buf);
        let stt_engine_for_reader = stt_engine.clone();
        let whisper_model_path_for_reader = whisper_model_path.clone();
        let whisper_language_for_reader = whisper_language.clone();
        let child_arc_for_reader = Arc::clone(&self.child);
        let control_addr_for_reader = Arc::clone(&self.control_addr);
        let reader_stop_signal = Arc::clone(&self.reader_stop);
        let reader_pid = child_pid;
        std::thread::Builder::new()
            .name("otoji-reader".into())
            .spawn({
                let stop = Arc::clone(&stop);
                let ptt = ptt_for_reader;
                let child_arc = child_arc_for_reader;
                let control_addr = control_addr_for_reader;
                move || {
                    let ptt_audio_buf = ptt_audio_buf_for_reader;
                    let stt_engine = stt_engine_for_reader;
                    let whisper_model_path = whisper_model_path_for_reader;
                    let whisper_language = whisper_language_for_reader;
                    let reader = BufReader::new(stdout);
                    let mut partial_text = String::new();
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
                                partial_text = text.clone();
                                platform.update_voice_subtitle(&text);
                                // Note-mode tray: ASR is mid-decode.
                                if ptt.is_none() {
                                    notify_tray(TrayState::Decoding);
                                }
                            }
                            AsrEvent::Final { text } => {
                                platform.update_voice_subtitle(&text);

                                if input_active.load(Ordering::Relaxed) {
                                    let prev = typed_text.lock().unwrap().clone();
                                    if !prev.is_empty() {
                                        for _ in prev.chars() {
                                            platform.key_tap(crate::key_code::KeyCode::Backspace);
                                        }
                                    }
                                    platform.type_text(&text);
                                    *typed_text.lock().unwrap() = text.clone();
                                }

                                partial_text.clear();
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
                                                        eprintln!("[CLX] note-translate: → {:?}", &tr[..tr.len().min(80)]);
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
                                if let Some(ref p) = ptt {
                                    p.on_ptt_partial(&text);
                                }
                            }
                            AsrEvent::PttFinal { text } => {
                                last_ptt_original = text.clone();
                                platform.update_voice_subtitle(&text);
                                // Force VAD off in the overlay — otoji stops
                                // receiving PCM after PTT release, so it can
                                // never observe the silence transition itself
                                // and would leave VAD stuck on.
                                super::wake_word::note_vad(false);
                                platform.update_voice_overlay(&[], false, &[], false);
                                if let Some(ref p) = ptt {
                                    p.on_ptt_final(&text);
                                }
                                // whisper upgrade: run whisper-cli on buffered PTT audio
                                // and replace SenseVoice result via ptt_upgrade path.
                                if stt_engine == "whisper" {
                                    let pcm_bytes = std::mem::take(&mut *ptt_audio_buf.lock().unwrap());
                                    if !pcm_bytes.is_empty() {
                                        let model = resolve_whisper_model(&whisper_model_path);
                                        let lang  = whisper_language.clone();
                                        let platform2 = Arc::clone(&platform);
                                        let ptt2 = ptt.clone();
                                        std::thread::Builder::new()
                                            .name("whisper-upgrade".into())
                                            .spawn(move || {
                                                if let Some(upgraded) = run_whisper_cli(&model, &lang, &pcm_bytes) {
                                                    eprintln!("[CLX] whisper-upgrade: {:?}", &upgraded[..upgraded.len().min(80)]);
                                                    platform2.update_voice_subtitle(&upgraded);
                                                    if let Some(ref p) = ptt2 {
                                                        p.on_ptt_upgrade(&upgraded);
                                                    }
                                                }
                                            })
                                            .ok();
                                    }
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
                            AsrEvent::Open => {
                                eprintln!("[CLX] voice-otoji: open — control socket ready");
                                // otoji's control socket is now bound. If PTT was
                                // pressed before the socket was ready, send it now.
                                if let Some(ref p) = ptt {
                                    // otoji owns the mic now; its "open" event is
                                    // our signal that capture is live (previously
                                    // flagged by clx's own mic callback via feed()).
                                    p.set_mic_ready();
                                    p.on_otoji_open();
                                }
                                if ptt.is_none() {
                                    notify_tray(TrayState::ListenSilent);
                                }
                            }
                            AsrEvent::Status { message } => {
                                eprintln!("[CLX] otoji-status: {}", message);
                            }
                            AsrEvent::Error { message } => {
                                eprintln!("[CLX] voice-otoji: error: {}", message);
                                platform.update_voice_subtitle(&format!("ERR: {}", message));
                            }
                            AsrEvent::Other => {}
                        }
                    }
                    eprintln!("[CLX] voice-otoji: reader thread exited");
                    // Auto-recovery: only act on the generation we read for.
                    // A newer start() may have replaced the slot, so check the
                    // PID before clearing — otherwise we'd orphan a live child.
                    let mut guard = child_arc.lock().unwrap();
                    let same_generation = guard.as_ref().map(|c| c.id()) == Some(reader_pid);
                    if same_generation {
                        // Take + wait reaps the zombie on Unix and frees fds.
                        if let Some(mut c) = guard.take() {
                            let _ = c.wait();
                        }
                        *control_addr.lock().unwrap() = None;
                        // Signal the mic capture thread / cpal stream to exit
                        // so a respawn doesn't stack a second mic on top.
                        reader_stop_signal.store(true, Ordering::Relaxed);
                        drop(guard);
                        platform.update_voice_subtitle("otoji exited — press V to restart");
                    }
                }
            })
            .ok();

        *guard = Some(child);
        // Record which binary this child runs so the warm pool can detect a
        // later rebuild and restart instead of pinning the stale process.
        *self.spawned_binary_fp.lock().unwrap() = otoji_binary_fingerprint();
        true
    }

    /// Stop the otoji subprocess and all its children.
    pub fn stop(&self) {
        self.reader_stop.store(true, Ordering::Relaxed);
        let mut guard = self.child.lock().unwrap();
        if let Some(ref mut child) = *guard {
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
    }

    pub fn is_running(&self) -> bool {
        self.child.lock().unwrap().is_some()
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

/// Auto-detect the largest non-test GGML model in the whisper.cpp share dir.
/// Returns the first model found if configured path is empty.
fn resolve_whisper_model(configured: &str) -> String {
    if !configured.is_empty() {
        return configured.to_string();
    }
    let dir = "/opt/homebrew/share/whisper-cpp";
    let Ok(entries) = std::fs::read_dir(dir) else {
        return String::new();
    };
    let mut best: Option<(u64, std::path::PathBuf)> = None;
    for entry in entries.flatten() {
        let p = entry.path();
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if !name.ends_with(".bin") || name.starts_with("for-tests-") {
            continue;
        }
        if let Ok(meta) = p.metadata() {
            let sz = meta.len();
            if best.as_ref().map_or(true, |(b, _)| sz > *b) {
                best = Some((sz, p));
            }
        }
    }
    best.map(|(_, p)| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Write raw i16 PCM bytes as a WAV file to a temp path, run whisper-cli,
/// return the trimmed transcript. Returns None on error or empty output.
/// The caller is responsible for any further cleanup if needed.
fn run_whisper_cli(model: &str, lang: &str, pcm_bytes: &[u8]) -> Option<String> {
    if model.is_empty() {
        eprintln!("[CLX] whisper-upgrade: no model found, skipping");
        return None;
    }
    let tmp = format!("/tmp/clx-ptt-whisper-{}.wav", std::process::id());
    // Prepend a proper WAV header for the accumulated PCM bytes (16kHz mono i16).
    let data_len = pcm_bytes.len() as u32;
    let sample_rate: u32 = 16000;
    let byte_rate: u32 = sample_rate * 2;
    let mut wav = Vec::with_capacity(44 + pcm_bytes.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36u32 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes()); // block align
    wav.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.extend_from_slice(pcm_bytes);
    if std::fs::write(&tmp, &wav).is_err() {
        eprintln!("[CLX] whisper-upgrade: failed to write temp WAV");
        return None;
    }
    let result = std::process::Command::new("whisper-cli")
        .args(["-m", model, "-f", &tmp, "-l", lang, "-np", "-nt"])
        .output();
    let _ = std::fs::remove_file(&tmp);
    match result {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if text.is_empty() {
                None
            } else {
                Some(text)
            }
        }
        Err(e) => {
            eprintln!("[CLX] whisper-upgrade: whisper-cli error: {e}");
            None
        }
    }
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
    fn wav_header_size() {
        let mut buf = Vec::new();
        write_wav_header(&mut buf).unwrap();
        assert_eq!(buf.len(), 44); // standard WAV header
    }
}
