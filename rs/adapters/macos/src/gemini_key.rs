//! The Gemini settings for `clx agent` and `clx observe`, which can talk only to
//! Google. A key of any other provider must never go there.
//!
//! Also compiled into the `clx-agent` binary, so it uses nothing from clx.

use capslockx_core::llm_client::LlmConfig;
use serde_json::Value;
use std::path::{Path, PathBuf};

pub const NO_KEY: &str = "This command needs a Gemini key, and found none. \
    Set one in CapsLockX Preferences, under API Keys, or in GEMINI_API_KEY. \
    Keys of other providers do not work here.";

/// The settings file that Preferences writes.
pub fn settings_path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("CapsLockX").join("config.json"))
}

/// Key and model from the settings file, or else the key from GEMINI_API_KEY.
pub fn load(settings: Option<&Path>) -> Option<LlmConfig> {
    let settings = settings
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(Value::Null);
    let (key, model) = choose(&settings, std::env::var("GEMINI_API_KEY").ok())?;
    Some(LlmConfig::from_key_and_model(&key, &model))
}

fn choose(settings: &Value, from_env: Option<String>) -> Option<(String, String)> {
    let text = |name: &str| settings[name].as_str().unwrap_or("").trim().to_string();
    // `llm_api_key` is from before there was one key for each provider, so it
    // can belong to any of them.
    let old = Some(text("llm_api_key")).filter(|key| is_google(key));
    let key = Some(text("gemini_api_key"))
        .filter(|key| !key.is_empty())
        .or(old)
        .or_else(|| from_env.map(|key| key.trim().to_string()))
        .filter(|key| !key.is_empty())?;

    let model = match text("llm_model") {
        model if model.starts_with("gemini") => model,
        // Empty means the best model Google offers. That works only for a key
        // whose provider the client can see.
        _ if is_google(&key) => String::new(),
        _ => "gemini-2.5-flash".to_string(),
    };
    Some((key, model))
}

fn is_google(key: &str) -> bool {
    key.starts_with("AIza")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn key(settings: Value, from_env: Option<&str>) -> Option<String> {
        choose(&settings, from_env.map(String::from)).map(|(key, _)| key)
    }

    #[test]
    fn finds_the_key_from_preferences() {
        let settings = json!({"gemini_api_key": "AIza-example", "llm_api_key": ""});
        assert_eq!(key(settings, None).unwrap(), "AIza-example");
    }

    #[test]
    fn never_takes_the_key_of_another_provider() {
        let settings = json!({
            "openai_api_key": "sk-example",
            "anthropic_api_key": "sk-ant-example",
            "elevenlabs_api_key": "xi-example",
            "llm_api_key": "sk-example",
        });
        assert_eq!(key(settings.clone(), None), None);
        assert_eq!(key(settings, Some("AIza-env")).unwrap(), "AIza-env");
    }

    #[test]
    fn takes_the_old_single_key_if_it_is_a_google_one() {
        let settings = json!({"llm_api_key": "AIza-old"});
        assert_eq!(key(settings, Some("AIza-env")).unwrap(), "AIza-old");
    }

    #[test]
    fn looks_at_the_environment_without_a_settings_file() {
        assert_eq!(key(Value::Null, Some("AIza-env")).unwrap(), "AIza-env");
        assert_eq!(key(Value::Null, Some(" ")), None);
        assert_eq!(key(Value::Null, None), None);
    }

    #[test]
    fn the_provider_is_always_google() {
        use capslockx_core::llm_client::LlmProvider;
        for stored in ["gemini-example", "claude-example", "org/model", ""] {
            // A key in another format; an empty model would send it elsewhere.
            let settings = json!({"gemini_api_key": "other-format", "llm_model": stored});
            let (key, model) = choose(&settings, None).unwrap();
            let config = LlmConfig::from_key_and_model(&key, &model);
            assert_eq!(config.provider, LlmProvider::Gemini);
        }
        let settings = json!({"gemini_api_key": "AIza-example", "llm_model": "gpt-example"});
        assert_eq!(choose(&settings, None).unwrap().1, "");
    }
}
