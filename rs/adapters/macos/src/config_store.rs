/// Persistent configuration – reads/writes ~/.config/CapsLockX/config.json.
use capslockx_core::access::{Allowed, TurnedOff};
use capslockx_core::{ClxConfig, SpeedConfig};
use serde::{Deserialize, Serialize};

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
    /// STT engine: "sherpa" (SenseVoice) or "whisper" (whisper.cpp)
    #[serde(default = "default_stt_engine")]
    pub stt_engine: String,
    /// VAD-based PTT auto-release silence threshold (ms). 0 = disabled.
    #[serde(default)]
    pub ptt_vad_auto_release_ms: u64,
    /// PTT polish provider: "gemini" | "openai" | "anthropic" | "auto".
    #[serde(default = "default_ptt_polish_provider")]
    pub ptt_polish_provider: String,
    /// PTT polish model override, e.g. "qwen2.5:7b". Empty = otoji default.
    #[serde(default)]
    pub ptt_polish_model: String,
    /// Path to a whisper.cpp GGML model file. Empty = auto-detect.
    #[serde(default)]
    pub whisper_model_path: String,
    /// BCP-47 language code for whisper-cli --language. Default "ja".
    #[serde(default = "default_whisper_language")]
    pub whisper_language: String,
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
    // Advanced voice/AEC thresholds
    #[serde(default = "default_aec_gain")]
    pub aec_gain: f32,
    #[serde(default = "default_noise_gate")]
    pub noise_gate: f32,
    #[serde(default = "default_speech_start_prob")]
    pub speech_start_prob: f32,
    #[serde(default = "default_speech_end_prob")]
    pub speech_end_prob: f32,
    #[serde(default = "default_speech_start_frames")]
    pub speech_start_frames: usize,
    #[serde(default = "default_silence_end_frames")]
    pub silence_end_frames: usize,
    /// VPIO AEC mode: "off" | "dual-only" | "always".
    #[serde(default = "default_aec_mode")]
    pub aec_mode: String,
    /// Allow overlay to be visible in screenshots/screen sharing.
    #[serde(default)]
    pub overlay_sharing: bool,
    /// Window cycle order (Space+Z): "column", "row", "x,y", "y,x",
    /// "diagonal", "linear", "id".
    #[serde(default = "default_window_cycle_order")]
    pub window_cycle_order: String,
    /// Window arrange order (Space+C tile/cascade): same options as cycle order.
    #[serde(default = "default_window_arrange_order")]
    pub window_arrange_order: String,

    // ── Voice translation (Phase 2) ───────────────────────────────────────
    /// Master toggle for PTT voice translation.
    #[serde(default)]
    pub translate_enabled: bool,
    /// Preset: "off", "learning", "interpreter", "chat", "conversation", "custom".
    #[serde(default = "default_translate_preset")]
    pub translate_preset: String,
    /// Target language BCP-47 code when direction=one_way.
    #[serde(default = "default_translate_target")]
    pub translate_target: String,
    /// Second language when direction=between (lang_a is translate_target).
    #[serde(default = "default_translate_other")]
    pub translate_other: String,
    /// "one_way" or "between".
    #[serde(default = "default_translate_direction")]
    pub translate_direction: String,
    /// What to type: "original", "translated", or "both".
    #[serde(default = "default_translate_type")]
    pub translate_type: String,
    /// Template for "both" mode. Placeholders: __ORIGINAL__, __TRANSLATION__.
    #[serde(default = "default_translate_both_template")]
    pub translate_both_template: String,
    /// TTS speech source: "original", "translated", or "off".
    #[serde(default = "default_translate_tts_source")]
    pub translate_tts_source: String,
    /// LLM provider for polish/translation: "gemini", "openai", "anthropic".
    #[serde(default = "default_translate_polish_provider")]
    pub translate_polish_provider: String,
    /// TTS provider: "gemini", "openai", "elevenlabs", "piper", "iflytek".
    #[serde(default = "default_translate_tts_provider")]
    pub translate_tts_provider: String,

    // ── Wake-word ─────────────────────────────────────────────────────────
    #[serde(default)]
    pub wake_word_enabled: bool,
    #[serde(default)]
    pub wake_word_model_dir: String,
    #[serde(default)]
    pub wake_word_keywords_file: String,
    #[serde(default = "default_wake_word_threshold")]
    pub wake_word_threshold: f32,
    #[serde(default = "default_wake_word_hold_ms")]
    pub wake_word_hold_ms: u64,

    // ── Note-mode translation ─────────────────────────────────────────────
    #[serde(default)]
    pub note_translate_enabled: bool,
    #[serde(default)]
    pub note_translate_target: String,

    /// Settings this build doesn't know. Kept so saving preferences here
    /// doesn't destroy them. Also what programs may do through `clx-do`, see [`clx_do`].
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

fn default_wake_word_threshold() -> f32 {
    0.25
}
fn default_wake_word_hold_ms() -> u64 {
    8000
}

fn default_translate_preset() -> String {
    "off".to_string()
}
fn default_translate_target() -> String {
    "English".to_string()
}
fn default_translate_other() -> String {
    "Japanese".to_string()
}
fn default_translate_direction() -> String {
    "one_way".to_string()
}
fn default_translate_type() -> String {
    "translated".to_string()
}
fn default_translate_both_template() -> String {
    "__ORIGINAL__\n__TRANSLATION__".to_string()
}
fn default_translate_tts_source() -> String {
    "original".to_string()
}
fn default_translate_polish_provider() -> String {
    "gemini".to_string()
}
fn default_translate_tts_provider() -> String {
    "gemini".to_string()
}

fn default_window_cycle_order() -> String {
    "y,x".to_string()
}
fn default_window_arrange_order() -> String {
    "y,x".to_string()
}

fn default_stt_engine() -> String {
    "sherpa".to_string()
}
fn default_whisper_language() -> String {
    "ja".to_string()
}
fn default_ptt_polish_provider() -> String {
    "openai".to_string()
}
fn default_tts_chain() -> String {
    "elevenlabs:rachel,gemini-2.5-flash-preview-tts,openai:tts-1,msedge,native".to_string()
}
fn default_stt_polish_chain() -> String {
    "mlx:qwen2.5-3b,llm-corrector,raw".to_string()
}
fn default_edit_speed() -> f64 {
    30.0
}
fn default_aec_gain() -> f32 {
    15.0
}
fn default_noise_gate() -> f32 {
    0.003
}
fn default_speech_start_prob() -> f32 {
    0.8
}
fn default_speech_end_prob() -> f32 {
    0.6
}
fn default_speech_start_frames() -> usize {
    10
}
fn default_silence_end_frames() -> usize {
    20
}
fn default_aec_mode() -> String {
    "always".to_string()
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
            mouse_speed: 1600.0,
            scroll_speed: 1600.0,
            stt_engine: "sherpa".to_string(),
            ptt_vad_auto_release_ms: 0,
            ptt_polish_provider: default_ptt_polish_provider(),
            ptt_polish_model: String::new(),
            whisper_model_path: String::new(),
            whisper_language: default_whisper_language(),
            gemini_api_key: String::new(),
            openai_api_key: String::new(),
            anthropic_api_key: String::new(),
            elevenlabs_api_key: String::new(),
            llm_api_key: String::new(),
            llm_model: String::new(),
            stt_correction: false,
            tts_chain: default_tts_chain(),
            stt_polish_chain: default_stt_polish_chain(),
            aec_gain: default_aec_gain(),
            noise_gate: default_noise_gate(),
            speech_start_prob: default_speech_start_prob(),
            speech_end_prob: default_speech_end_prob(),
            speech_start_frames: default_speech_start_frames(),
            silence_end_frames: default_silence_end_frames(),
            aec_mode: default_aec_mode(),
            overlay_sharing: false,
            window_cycle_order: default_window_cycle_order(),
            window_arrange_order: default_window_arrange_order(),
            translate_enabled: false,
            translate_preset: default_translate_preset(),
            translate_target: default_translate_target(),
            translate_other: default_translate_other(),
            translate_direction: default_translate_direction(),
            translate_type: default_translate_type(),
            translate_both_template: default_translate_both_template(),
            translate_tts_source: default_translate_tts_source(),
            translate_polish_provider: default_translate_polish_provider(),
            translate_tts_provider: default_translate_tts_provider(),
            wake_word_enabled: false,
            wake_word_model_dir: String::new(),
            wake_word_keywords_file: String::new(),
            wake_word_threshold: default_wake_word_threshold(),
            wake_word_hold_ms: default_wake_word_hold_ms(),
            note_translate_enabled: false,
            note_translate_target: String::new(),
            extra: serde_json::Map::new(),
        }
    }
}

impl FullConfig {
    #[cfg(test)]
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
            stt_engine: cfg.stt_engine.clone(),
            ptt_vad_auto_release_ms: cfg.ptt_vad_auto_release_ms,
            ptt_polish_provider: cfg.ptt_polish_provider.clone(),
            ptt_polish_model: cfg.ptt_polish_model.clone(),
            whisper_model_path: cfg.whisper_model_path.clone(),
            whisper_language: cfg.whisper_language.clone(),
            gemini_api_key: cfg.gemini_api_key.clone(),
            openai_api_key: cfg.openai_api_key.clone(),
            anthropic_api_key: cfg.anthropic_api_key.clone(),
            elevenlabs_api_key: cfg.elevenlabs_api_key.clone(),
            llm_api_key: String::new(),
            llm_model: String::new(),
            stt_correction: cfg.stt_correction,
            tts_chain: cfg.tts_chain.clone(),
            stt_polish_chain: cfg.stt_polish_chain.clone(),
            aec_gain: cfg.aec_gain,
            noise_gate: cfg.noise_gate,
            speech_start_prob: cfg.speech_start_prob,
            speech_end_prob: cfg.speech_end_prob,
            speech_start_frames: cfg.speech_start_frames,
            silence_end_frames: cfg.silence_end_frames,
            aec_mode: cfg.aec_mode.clone(),
            overlay_sharing: false, // not in ClxConfig, default false
            window_cycle_order: default_window_cycle_order(),
            window_arrange_order: default_window_arrange_order(),
            translate_enabled: false,
            translate_preset: default_translate_preset(),
            translate_target: default_translate_target(),
            translate_other: default_translate_other(),
            translate_direction: default_translate_direction(),
            translate_type: default_translate_type(),
            translate_both_template: default_translate_both_template(),
            translate_tts_source: default_translate_tts_source(),
            translate_polish_provider: default_translate_polish_provider(),
            translate_tts_provider: default_translate_tts_provider(),
            wake_word_enabled: cfg.wake_word_enabled,
            wake_word_model_dir: cfg.wake_word_model_dir.clone(),
            wake_word_keywords_file: cfg.wake_word_keywords_file.clone(),
            wake_word_threshold: cfg.wake_word_threshold,
            wake_word_hold_ms: cfg.wake_word_hold_ms,
            note_translate_enabled: cfg.note_translate_enabled,
            note_translate_target: cfg.note_translate_target.clone(),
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
            ptt_vad_auto_release_ms: self.ptt_vad_auto_release_ms,
            ptt_polish_provider: self.ptt_polish_provider,
            ptt_polish_model: self.ptt_polish_model,
            whisper_model_path: self.whisper_model_path,
            whisper_language: self.whisper_language,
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
            aec_gain: self.aec_gain,
            noise_gate: self.noise_gate,
            speech_start_prob: self.speech_start_prob,
            speech_end_prob: self.speech_end_prob,
            speech_start_frames: self.speech_start_frames,
            silence_end_frames: self.silence_end_frames,
            aec_mode: self.aec_mode,
            wake_word_enabled: self.wake_word_enabled,
            wake_word_model_dir: self.wake_word_model_dir,
            wake_word_keywords_file: self.wake_word_keywords_file,
            wake_word_threshold: self.wake_word_threshold,
            wake_word_hold_ms: self.wake_word_hold_ms,
            note_translate_enabled: self.note_translate_enabled,
            note_translate_target: self.note_translate_target,
            // Brainstorm local-first fields (added on the Windows/rust-port side;
            // not surfaced in the macOS FullConfig yet) — use ClxConfig defaults
            // so this initializer stays complete after the beta↔main merge.
            prefer_local: true,
            local_model: String::new(),
        }
    }
}

pub fn config_path() -> std::path::PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("CapsLockX")
        .join("config.json")
}

type Settings = serde_json::Map<String, serde_json::Value>;

/// Read the text of the settings file. The old single key goes to its provider,
/// so that Preferences shows it and can clear it.
fn parse(text: &str) -> serde_json::Result<FullConfig> {
    let mut cfg: FullConfig = serde_json::from_str(text)?;
    let field = match cfg.llm_api_key.as_str() {
        key if key.starts_with("AIza") => &mut cfg.gemini_api_key,
        key if key.starts_with("sk-ant-") => &mut cfg.anthropic_api_key,
        key if key.starts_with("sk-") => &mut cfg.openai_api_key,
        _ => return Ok(cfg),
    };
    let old = std::mem::take(&mut cfg.llm_api_key);
    if field.is_empty() {
        *field = old;
    }
    Ok(cfg)
}

/// The settings in `stored`, the text of the settings file, with `changes` laid
/// over them. A missing or empty file counts as the defaults. Text that is not
/// valid settings is an error, so that a damaged file is never replaced.
fn lay_over(stored: Option<&str>, changes: &Settings) -> Result<FullConfig, &'static str> {
    let before = match stored.map(str::trim) {
        None | Some("") => FullConfig::default(),
        Some(text) => {
            parse(text).map_err(|_| "config.json is damaged. Repair it or move it away.")?
        }
    };
    let Ok(serde_json::Value::Object(mut merged)) = serde_json::to_value(before) else {
        return Err("the stored settings cannot be used");
    };
    merged.extend(changes.clone());
    serde_json::from_value(merged.into()).map_err(|_| "a setting has a wrong value")
}

/// Change only the given settings in the settings file. Returns all of them.
pub fn save_changes(changes: &Settings) -> Result<FullConfig, &'static str> {
    let stored = match std::fs::read_to_string(config_path()) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return Err("config.json cannot be read"),
    };
    // If they were turned off without it, the file learns it now.
    let full = lay_over(stored.as_deref(), &with_switches(changes, clx_do()))?;
    save(&full).map_err(|_| "config.json cannot be written")?;
    TURNED_OFF.forget();
    Ok(full)
}

#[cfg(test)]
mod save_changes_tests {
    use super::*;
    use serde_json::json;

    fn changes(value: serde_json::Value) -> Settings {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn a_change_keeps_every_setting_it_does_not_name() {
        let stored = json!({
            "scroll_speed": 100.0,
            "stt_engine": "whisper",
            "llm_model": "example-model",
            "translate_target": "French",
            "gemini_api_key": "stored-key",
            "from_a_newer_version": [1, 2],
        })
        .to_string();
        let full = lay_over(Some(&stored), &changes(json!({"scroll_speed": 200.0}))).unwrap();
        let saved = serde_json::to_value(&full).unwrap();
        assert_eq!(saved["scroll_speed"], 200.0);
        assert_eq!(saved["stt_engine"], "whisper");
        assert_eq!(saved["llm_model"], "example-model");
        assert_eq!(saved["translate_target"], "French");
        assert_eq!(saved["gemini_api_key"], "stored-key");
        assert_eq!(saved["from_a_newer_version"], json!([1, 2]));
    }

    #[test]
    fn a_setting_can_be_cleared() {
        let stored = r#"{"gemini_api_key": "stored-key"}"#;
        let full = lay_over(Some(stored), &changes(json!({"gemini_api_key": ""}))).unwrap();
        assert_eq!(full.gemini_api_key, "");
    }

    #[test]
    fn the_old_single_key_goes_to_its_provider_and_can_be_cleared() {
        let stored = r#"{"llm_api_key": "AIza-old"}"#;
        let full = lay_over(Some(stored), &changes(json!({"use_insert": true}))).unwrap();
        assert_eq!(full.gemini_api_key, "AIza-old");
        assert_eq!(full.llm_api_key, "");
        let full = lay_over(Some(stored), &changes(json!({"gemini_api_key": ""}))).unwrap();
        assert_eq!(full.into_clx_config().gemini_api_key, "");
    }

    #[test]
    fn the_old_single_key_never_replaces_a_new_one() {
        let read = |stored: serde_json::Value| parse(&stored.to_string()).unwrap();
        let cfg = read(json!({"llm_api_key": "sk-ant-old", "anthropic_api_key": "sk-ant-new"}));
        assert_eq!(cfg.anthropic_api_key, "sk-ant-new");
        let cfg = read(json!({"llm_api_key": "sk-old"}));
        assert_eq!(cfg.openai_api_key, "sk-old");
        // No provider can be seen in this one, so it stays where it was.
        let cfg = read(json!({"llm_api_key": "other"}));
        assert_eq!(cfg.llm_api_key, "other");
    }

    #[test]
    fn a_missing_or_empty_file_counts_as_the_defaults() {
        for stored in [None, Some(""), Some(" \n")] {
            let full = lay_over(stored, &changes(json!({"use_insert": true}))).unwrap();
            assert!(full.use_insert);
            assert!(full.use_capslock);
            assert_eq!(full.scroll_speed, FullConfig::default().scroll_speed);
        }
    }

    #[test]
    fn a_damaged_file_or_a_wrong_value_is_an_error() {
        let change = changes(json!({"use_insert": true}));
        assert!(lay_over(Some(r#"{"use_space": tr"#), &change).is_err());
        assert!(lay_over(Some(r#"{"cursor_speed": "fast"}"#), &change).is_err());
        assert!(lay_over(None, &changes(json!({"cursor_speed": null}))).is_err());
    }

    #[test]
    fn what_programs_may_do_is_off_in_a_file_with_a_mistake() {
        let both = Allowed {
            act: true,
            read: true,
            ..Allowed::NOTHING
        };
        let on = r#""clx_do_act": true, "clx_do_read": true"#;
        assert_eq!(allowed_by(&format!("{{{on}}}")), Some(both));
        for bad in [
            "",
            "{",
            &format!("{{{on}"),
            &format!("{{{on}, \"cursor_speed\": \"fast\"}}"),
        ] {
            assert_eq!(allowed_by(bad), None, "{bad}");
        }
    }

    /// They were turned off while the file could not be changed. The next change of
    /// something else must not turn them on again.
    #[test]
    fn a_save_writes_what_programs_may_do_now() {
        let stored = r#"{"clx_do_act": true, "clx_do_read": true}"#;
        let save = |change, now| {
            let full = lay_over(Some(stored), &with_switches(&changes(change), now)).unwrap();
            let allowed = Allowed::of(&full.extra.into());
            assert!(!allowed.capture && !allowed.outside);
            (allowed.act, allowed.read)
        };
        let off = Allowed::NOTHING;
        assert_eq!(save(json!({"use_insert": true}), off), (false, false));
        assert_eq!(save(json!({"clx_do_act": true}), off), (true, false));
        let now = Allowed {
            act: true,
            read: true,
            ..off
        };
        assert_eq!(save(json!({"use_insert": true}), now), (true, true));
        assert_eq!(save(json!({"clx_do_read": false}), now), (true, false));
    }

    /// An empty folder of its own for one test.
    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("clx-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn writing_replaces_the_file_and_leaves_nothing_else() {
        use std::os::unix::fs::PermissionsExt;
        let dir = folder("replace");
        let path = dir.join("config.json");
        for text in ["{}", "{\"use_insert\": true}", "{}"] {
            replace_file(&path, text).unwrap();
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_link_to_the_settings_file_stays_a_link() {
        let dir = folder("link");
        let (real, link) = (dir.join("real.json"), dir.join("config.json"));
        std::fs::write(&real, "{}").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        replace_file(&link, "{\"use_insert\": true}").unwrap();
        assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(
            std::fs::read_to_string(&real).unwrap(),
            "{\"use_insert\": true}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_failed_write_keeps_the_old_file() {
        let dir = folder("failed");
        let path = dir.join("config.json");
        std::fs::write(&path, "old").unwrap();
        // The new file cannot be opened, because a folder has its name.
        std::fs::create_dir(dir.join("config.json.new")).unwrap();
        assert!(replace_file(&path, "new").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "old");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_next_load_gives_what_was_saved() {
        let full = lay_over(None, &changes(json!({"window_cycle_order": "row"}))).unwrap();
        let text = serde_json::to_string(&full).unwrap();
        let again: FullConfig = serde_json::from_str(&text).unwrap();
        assert_eq!(again.window_cycle_order, "row");
    }
}

#[cfg(test)]
mod arrange_preference_tests {
    use super::*;

    #[test]
    fn arrange_preference_round_trips_and_old_configs_default_to_stacked() {
        let mut core = ClxConfig::default();
        core.window_arrange_side_by_side = true;
        let full = FullConfig::from_clx_config(&core);
        let mut json = serde_json::to_value(full).unwrap();
        let restored: FullConfig = serde_json::from_value(json.clone()).unwrap();
        assert!(restored.into_clx_config().window_arrange_side_by_side);
        json.as_object_mut()
            .unwrap()
            .remove("window_arrange_side_by_side");
        let legacy: FullConfig = serde_json::from_value(json).unwrap();
        assert!(!legacy.into_clx_config().window_arrange_side_by_side);
    }
}

pub fn load() -> FullConfig {
    let path = config_path();
    if let Ok(data) = std::fs::read_to_string(&path) {
        match parse(&data) {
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

/// `changes`, and what programs may do `now`, where they say nothing about it.
fn with_switches(changes: &Settings, now: Allowed) -> Settings {
    let mut changes = changes.clone();
    for (key, on) in now.switches() {
        changes.entry(key).or_insert(on.into());
    }
    changes
}

static TURNED_OFF: TurnedOff = TurnedOff::new();

/// What programs may do through `clx-do` now.
pub fn clx_do() -> Allowed {
    TURNED_OFF.over(clx_do_in_file())
}

/// `None` if it cannot be read, and then nothing is allowed.
fn clx_do_in_file() -> Option<Allowed> {
    match std::fs::read_to_string(config_path()) {
        Ok(text) => allowed_by(&text),
        // There is none yet.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Allowed::NOTHING),
        Err(_) => None,
    }
}

/// What the text of the settings file allows. With a mistake in it all settings are the
/// defaults, as in [`load`], and nothing is allowed.
fn allowed_by(text: &str) -> Option<Allowed> {
    let full = parse(text).ok()?;
    Some(Allowed::of(&full.extra.into()))
}

/// Do not let programs do anything any more. If the file cannot be changed, this counts
/// until clx ends.
/// `shown` is what the menu said until now.
pub fn turn_off_clx_do(shown: Allowed) -> Result<FullConfig, &'static str> {
    let saved = save_changes(&with_switches(&Settings::new(), Allowed::NOTHING));
    if saved.is_err() {
        TURNED_OFF.although(clx_do_in_file().unwrap_or(shown));
    }
    saved
}

/// All settings for a page that shows them, with what programs may do now. The file can say
/// something else, see [`turn_off_clx_do`].
pub fn load_to_show() -> FullConfig {
    let mut full = load();
    for (key, on) in clx_do().switches() {
        full.extra.insert(key.into(), on.into());
    }
    full
}

fn save(cfg: &FullConfig) -> std::io::Result<()> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    replace_file(&path, &serde_json::to_string_pretty(cfg)?)
}

/// Write a new file beside the old one and move it into place, so that a full
/// disk or a crash leaves the old settings as they were. Only the user can read
/// it, because it holds API keys. If `path` is a link, the link stays.
fn replace_file(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let new = path.with_extension("json.new");
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&new)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    std::fs::rename(new, path)
}

// ── Otoji config overlay ─────────────────────────────────────────────────────
//
// Reads only the voice-relevant fields from the otoji config file.
// Unknown fields are ignored by serde, so this remains forward-compatible
// even as the otoji config gains new fields.

/// Voice fields that otoji owns. Parsed from otoji's config.json
/// and merged into CLX's FullConfig on startup and on mtime change.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
pub struct OtojiVoiceOverride {
    pub stt_engine: String,
    pub ptt_vad_auto_release_ms: u64,
    pub ptt_polish_provider: String,
    pub ptt_polish_model: String,
    pub whisper_model_path: String,
    pub whisper_language: String,
    pub stt_correction: bool,
    pub tts_chain: String,
    pub stt_polish_chain: String,
    pub aec_gain: f32,
    pub noise_gate: f32,
    pub speech_start_prob: f32,
    pub speech_end_prob: f32,
    pub speech_start_frames: usize,
    pub silence_end_frames: usize,
    pub aec_mode: String,
    pub overlay_sharing: bool,
    pub translate_enabled: bool,
    pub translate_preset: String,
    pub translate_target: String,
    pub translate_other: String,
    pub translate_direction: String,
    pub translate_type: String,
    pub translate_both_template: String,
    pub translate_tts_source: String,
    pub translate_polish_provider: String,
    pub translate_tts_provider: String,
    pub note_translate_enabled: bool,
    pub note_translate_target: String,
}

/// Path to the otoji config file.
pub fn otoji_config_path() -> std::path::PathBuf {
    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME") {
        return std::path::PathBuf::from(home)
            .join("Library/Application Support/otoji/config.json");
    }
    dirs::data_local_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("otoji/config.json")
}

/// mtime (secs since epoch) of the otoji config file. Returns 0 if absent.
pub fn otoji_config_mtime() -> u64 {
    std::fs::metadata(otoji_config_path())
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Load the otoji voice override config. Returns `None` if the file doesn't exist.
pub fn load_otoji_voice_override() -> Option<OtojiVoiceOverride> {
    let path = otoji_config_path();
    let data = std::fs::read_to_string(&path).ok()?;
    match serde_json::from_str::<OtojiVoiceOverride>(&data) {
        Ok(v) => Some(v),
        Err(e) => {
            eprintln!("[CLX] otoji config parse error: {}", e);
            None
        }
    }
}

/// Apply an otoji voice override on top of a FullConfig.
/// Otoji owns all voice settings — every field is applied unconditionally
/// once the otoji config file exists. CLX voice fields in FullConfig become
/// subordinate to the otoji config.
pub fn apply_otoji_override(cfg: &mut FullConfig, ov: &OtojiVoiceOverride) {
    cfg.stt_engine = ov.stt_engine.clone();
    cfg.ptt_vad_auto_release_ms = ov.ptt_vad_auto_release_ms;
    cfg.ptt_polish_provider = ov.ptt_polish_provider.clone();
    cfg.ptt_polish_model = ov.ptt_polish_model.clone();
    cfg.whisper_model_path = ov.whisper_model_path.clone();
    cfg.whisper_language = ov.whisper_language.clone();
    cfg.stt_correction = ov.stt_correction;
    cfg.tts_chain = ov.tts_chain.clone();
    cfg.stt_polish_chain = ov.stt_polish_chain.clone();
    cfg.aec_gain = ov.aec_gain;
    cfg.noise_gate = ov.noise_gate;
    cfg.speech_start_prob = ov.speech_start_prob;
    cfg.speech_end_prob = ov.speech_end_prob;
    cfg.speech_start_frames = ov.speech_start_frames;
    cfg.silence_end_frames = ov.silence_end_frames;
    cfg.aec_mode = ov.aec_mode.clone();
    cfg.overlay_sharing = ov.overlay_sharing;
    cfg.translate_enabled = ov.translate_enabled;
    cfg.translate_preset = ov.translate_preset.clone();
    cfg.translate_target = ov.translate_target.clone();
    cfg.translate_other = ov.translate_other.clone();
    cfg.translate_direction = ov.translate_direction.clone();
    cfg.translate_type = ov.translate_type.clone();
    cfg.translate_both_template = ov.translate_both_template.clone();
    cfg.translate_tts_source = ov.translate_tts_source.clone();
    cfg.translate_polish_provider = ov.translate_polish_provider.clone();
    cfg.translate_tts_provider = ov.translate_tts_provider.clone();
    cfg.note_translate_enabled = ov.note_translate_enabled;
    cfg.note_translate_target = ov.note_translate_target.clone();
}
