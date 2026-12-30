/// Persistent configuration – reads/writes %APPDATA%\CapsLockX\config.json.
use capslockx_core::access::{Allowed, TurnedOff};
use capslockx_core::{ClxConfig, SpeedConfig};
use serde::{Deserialize, Serialize};

/// What a file does not have is as in `default()`: it can hold no more than the one thing that
/// somebody has changed.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FullConfig {
    pub use_capslock: bool,
    pub use_space: bool,
    pub use_insert: bool,
    pub use_scroll_lock: bool,
    pub use_ralt: bool,
    #[serde(default)]
    pub window_arrange_side_by_side: bool,
    pub cursor_speed: f64,
    #[serde(default = "default_edit_speed")]
    pub page_speed: f64,
    #[serde(default = "default_edit_speed")]
    pub tab_speed: f64,
    #[serde(default = "default_edit_speed")]
    pub action_speed: f64,
    pub mouse_speed: f64,
    pub scroll_speed: f64,
    #[serde(default)]
    pub request_admin: bool,
    /// Auto-upgrade (git pull --ff-only) + rebuild on startup when running from
    /// a local git checkout and the binary is behind HEAD. See self_update.rs.
    #[serde(default = "default_auto_rebuild")]
    pub auto_rebuild: bool,
    /// STT engine: "sherpa" (SenseVoice) or "whisper"
    #[serde(default = "default_stt_engine")]
    pub stt_engine: String,
    #[serde(default)]
    pub gemini_api_key: String,
    #[serde(default)]
    pub openai_api_key: String,
    #[serde(default)]
    pub anthropic_api_key: String,
    #[serde(default)]
    pub elevenlabs_api_key: String,
    /// Backwards compat: old single key migrates to gemini/openai based on prefix.
    #[serde(default)]
    pub llm_api_key: String,
    #[serde(default)]
    pub llm_model: String,
    #[serde(default)]
    pub stt_correction: bool,
    /// TTS fallback chain (comma-separated provider names).
    #[serde(default = "default_tts_chain")]
    pub tts_chain: String,
    /// STT polishing fallback chain (comma-separated stage names).
    #[serde(default = "default_stt_polish_chain")]
    pub stt_polish_chain: String,
    /// Brainstorm: prefer a local LLM (Ollama) over cloud APIs. Default true.
    #[serde(default = "default_prefer_local")]
    pub prefer_local: bool,
    /// Brainstorm local model tag (e.g. "qwen2.5:7b"). Empty = auto-recommend.
    #[serde(default)]
    pub local_model: String,
    /// What this version does not know, and what programs may do through `clx-do`, see
    /// `capslockx_core::access`. `save` leaves the latter as it is in the file.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

fn default_edit_speed() -> f64 {
    30.0
}
fn default_stt_engine() -> String {
    "sherpa".to_string()
}
fn default_tts_chain() -> String {
    "elevenlabs:rachel,gemini-2.5-flash-preview-tts,openai:tts-1,msedge,native".to_string()
}
fn default_stt_polish_chain() -> String {
    "mlx:qwen2.5-3b,llm-corrector,raw".to_string()
}
fn default_prefer_local() -> bool {
    true
}
fn default_auto_rebuild() -> bool {
    true
}

impl Default for FullConfig {
    fn default() -> Self {
        Self {
            use_capslock: true,
            use_space: true,
            use_insert: false,
            use_scroll_lock: false,
            use_ralt: false,
            window_arrange_side_by_side: false,
            cursor_speed: 60.0,
            page_speed: 30.0,
            tab_speed: 30.0,
            action_speed: 30.0,
            mouse_speed: 5900.0,
            scroll_speed: 1600.0,
            request_admin: false,
            auto_rebuild: true,
            stt_engine: "sherpa".to_string(),
            gemini_api_key: String::new(),
            openai_api_key: String::new(),
            anthropic_api_key: String::new(),
            elevenlabs_api_key: String::new(),
            llm_api_key: String::new(),
            llm_model: String::new(),
            stt_correction: false,
            tts_chain: default_tts_chain(),
            stt_polish_chain: default_stt_polish_chain(),
            prefer_local: true,
            local_model: String::new(),
            extra: serde_json::Map::new(),
        }
    }
}

impl FullConfig {
    pub fn from_clx_config(cfg: &ClxConfig) -> Self {
        Self {
            use_capslock: cfg.use_capslock,
            use_space: cfg.use_space,
            use_insert: cfg.use_insert,
            use_scroll_lock: cfg.use_scroll_lock,
            use_ralt: cfg.use_ralt,
            window_arrange_side_by_side: cfg.window_arrange_side_by_side,
            cursor_speed: cfg.speed.cursor_speed,
            page_speed: cfg.speed.page_speed,
            tab_speed: cfg.speed.tab_speed,
            action_speed: cfg.speed.action_speed,
            mouse_speed: cfg.speed.mouse_speed,
            scroll_speed: cfg.speed.scroll_speed,
            request_admin: false,
            auto_rebuild: true,
            stt_engine: cfg.stt_engine.clone(),
            gemini_api_key: cfg.gemini_api_key.clone(),
            openai_api_key: cfg.openai_api_key.clone(),
            anthropic_api_key: cfg.anthropic_api_key.clone(),
            elevenlabs_api_key: cfg.elevenlabs_api_key.clone(),
            llm_api_key: String::new(),
            llm_model: String::new(),
            stt_correction: cfg.stt_correction,
            tts_chain: cfg.tts_chain.clone(),
            stt_polish_chain: cfg.stt_polish_chain.clone(),
            prefer_local: cfg.prefer_local,
            local_model: cfg.local_model.clone(),
            extra: serde_json::Map::new(),
        }
    }

    pub fn into_clx_config(self) -> ClxConfig {
        ClxConfig {
            use_capslock: self.use_capslock,
            use_space: self.use_space,
            use_insert: self.use_insert,
            use_scroll_lock: self.use_scroll_lock,
            use_ralt: self.use_ralt,
            window_arrange_side_by_side: self.window_arrange_side_by_side,
            speed: SpeedConfig {
                cursor_speed: self.cursor_speed,
                page_speed: self.page_speed,
                tab_speed: self.tab_speed,
                action_speed: self.action_speed,
                mouse_speed: self.mouse_speed,
                scroll_speed: self.scroll_speed,
            },
            stt_engine: self.stt_engine,
            // Migrate old single llm_api_key to per-provider keys.
            gemini_api_key: if !self.gemini_api_key.is_empty() {
                self.gemini_api_key
            } else if self.llm_api_key.starts_with("AIza") {
                self.llm_api_key.clone()
            } else {
                String::new()
            },
            openai_api_key: if !self.openai_api_key.is_empty() {
                self.openai_api_key
            } else if self.llm_api_key.starts_with("sk-")
                && !self.llm_api_key.starts_with("sk-ant-")
            {
                self.llm_api_key.clone()
            } else {
                String::new()
            },
            anthropic_api_key: if !self.anthropic_api_key.is_empty() {
                self.anthropic_api_key
            } else if self.llm_api_key.starts_with("sk-ant-") {
                self.llm_api_key.clone()
            } else {
                String::new()
            },
            elevenlabs_api_key: self.elevenlabs_api_key,
            stt_correction: self.stt_correction,
            tts_chain: self.tts_chain,
            stt_polish_chain: self.stt_polish_chain,
            // Set explicitly: default prefer_local is true, so omitting here
            // would mask a stored `false`.
            prefer_local: self.prefer_local,
            local_model: self.local_model,
            ..ClxConfig::default()
        }
    }
}

pub fn config_path() -> std::path::PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("CapsLockX")
        .join("config.json")
}

static TURNED_OFF: TurnedOff = TurnedOff::new();

/// What programs may do through `clx-do` now.
pub fn clx_do() -> Allowed {
    TURNED_OFF.over(Allowed::from_settings(&config_path()))
}

/// Do not let programs do anything any more. If the file cannot be changed, this counts
/// until clx ends. `shown` is what the menu said until now.
pub fn turn_off_clx_do(shown: Allowed) -> std::io::Result<()> {
    let saved = change_clx_do(&Allowed::NOTHING.switches());
    if saved.is_err() {
        TURNED_OFF.although(Allowed::from_settings(&config_path()).unwrap_or(shown));
    }
    saved
}

/// All settings for a page that shows them, with what programs may do now.
pub fn load_to_show() -> FullConfig {
    let mut cfg = load();
    for (key, on) in clx_do().switches() {
        cfg.extra.insert(key.into(), on.into());
    }
    cfg
}

/// Change what programs may do. The rest of the file stays as it is.
pub fn change_clx_do(switches: &[(&str, bool)]) -> std::io::Result<()> {
    let path = config_path();
    let mut settings = match std::fs::read(&path) {
        Ok(text) => serde_json::from_slice::<serde_json::Map<_, _>>(&text)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::Map::new(),
        Err(e) => return Err(e),
    };
    for (key, on) in switches {
        settings.insert((*key).into(), (*on).into());
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    replace_file(&path, &serde_json::to_string_pretty(&settings)?)
}

/// Write a new file beside the old one and move it into place. Others read this file at any
/// moment, and half of it would say that programs may do nothing.
fn replace_file(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    // If it is a link, the link stays.
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    // The preferences window is another process, and can save in the same moment.
    let new = path.with_extension(format!("json.{}", std::process::id()));
    let moved = std::fs::write(&new, text).and_then(|()| std::fs::rename(&new, path));
    if moved.is_err() {
        let _ = std::fs::remove_file(new);
    }
    moved
}

pub fn load() -> FullConfig {
    let path = config_path();
    if let Ok(data) = std::fs::read_to_string(&path) {
        match serde_json::from_str::<FullConfig>(&data) {
            Ok(cfg) => {
                eprintln!(
                    "[CLX] config: stt_correction={} llm_key={} llm_model={}",
                    cfg.stt_correction,
                    if cfg.llm_api_key.is_empty() {
                        "none"
                    } else {
                        "set"
                    },
                    cfg.llm_model
                );
                cfg
            }
            Err(e) => {
                eprintln!("[CLX] config parse error: {} — using defaults", e);
                FullConfig::default()
            }
        }
    } else {
        FullConfig::default()
    }
}

/// A file with a mistake in it stays: [`load`] has given the defaults for it, and with them
/// every setting and every API key of the user would be gone.
pub fn save(cfg: &FullConfig) -> Result<(), String> {
    let failed = |why: String| {
        eprintln!("[CLX] config not saved: {why}");
        Err(why)
    };
    match std::fs::read(config_path()) {
        Ok(text) if !text.trim_ascii().is_empty() => {
            if let Err(e) = serde_json::from_slice::<FullConfig>(&text) {
                return failed(format!("config.json has a mistake in it: {e}"));
            }
        }
        _ => {}
    }
    let mut cfg = cfg.clone();
    // Whoever calls this does not show these, and may have loaded them long ago. Meanwhile
    // the user can have turned them off in the menu.
    for (key, on) in clx_do().switches() {
        cfg.extra.insert(key.into(), on.into());
    }
    let path = config_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let saved = serde_json::to_string_pretty(&cfg)
        .map_err(std::io::Error::from)
        .and_then(|json| replace_file(&path, &json));
    saved.or_else(|e| failed(e.to_string()))
}

/// Where the user's gesture bindings live: `%APPDATA%\CapsLockX\bindings.clx`.
///
/// A separate file from `config.json` on purpose. config.json is a typed struct
/// that clx serialises; bindings are a list the user edits by hand, and mixing
/// hand-edited lines into a file that gets rewritten programmatically is how
/// comments and formatting get eaten.
pub fn bindings_path() -> std::path::PathBuf {
    config_path().with_file_name("bindings.clx")
}

/// Read and parse the bindings file. Missing file is not an error — most people
/// will never create one.
pub fn load_bindings() -> capslockx_core::bindings::Bindings {
    let path = bindings_path();
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let parsed = capslockx_core::bindings::Bindings::parse(&text);
            // Problems are reported, never swallowed: a binding that silently does
            // nothing is the most annoying possible outcome, and the user cannot
            // see this file being parsed.
            for (line, why) in &parsed.problems {
                eprintln!("[CLX] bindings: {}:{line}: {why}", path.display());
            }
            eprintln!(
                "[CLX] bindings: {} loaded from {}",
                parsed.len(),
                path.display()
            );
            parsed
        }
        Err(_) => capslockx_core::bindings::Bindings::default(),
    }
}
