use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
/// CLX-Brainstorm — Agent loop with persistent chat history.
///
/// Keybindings:
///   CLX+B       — Open prompt, send to LLM, stream response (continues chat)
///   CLX+Shift+B — Clear chat history, start fresh
///   ESC         — Dismiss overlay
///
/// The agent maintains conversation history across multiple CLX+B presses.
/// Each interaction appends to the history, giving the LLM full context.
use std::sync::Arc;
use std::sync::Mutex;

use crate::agent::agent_chat;
use crate::key_code::{KeyCode, Modifiers};
use crate::llm_client::{LlmConfig, Message};
use crate::platform::Platform;

const STATE_IDLE: u8 = 0;
const STATE_STREAMING: u8 = 1;
const STATE_DONE: u8 = 2;

const SYSTEM_PROMPT: &str = "\
You are CapsLockX Brainstorm, a helpful assistant embedded in a desktop productivity tool. \
Answer concisely and helpfully. Use the same language as the user's input. \
If given code or text, help with it. You can see the conversation history for context. \
Only use the speak tool when the user explicitly asks to read aloud or pronounce something.";

const HISTORY_FILENAME: &str = "brainstorm_history.json";

pub struct BrainstormModule {
    platform: Arc<dyn Platform>,
    state: AtomicU8,
    cancel: Arc<AtomicBool>,
    /// Generation counter — incremented on each new turn, so old turns stop.
    generation: AtomicU32,
    /// In-memory chat history for the current session.
    history: Mutex<Vec<Message>>,
    /// Last response for re-show.
    last_response: Mutex<String>,
    /// LLM config (behind Mutex for hot-reload from prefs). `Arc` because it is
    /// filled in by the background resolver spawned in `new`.
    llm_config: Arc<Mutex<Option<LlmConfig>>>,
    /// True while that resolver is still running, so an early CLX+B can say
    /// "not ready yet" rather than the misleading "no API key configured".
    llm_resolving: Arc<AtomicBool>,
    /// Whether "keep history" is checked (persists across restarts).
    keep_history: AtomicBool,
}

fn history_path() -> std::path::PathBuf {
    // Unit tests write and delete this file, so they get one of their own.
    if cfg!(test) {
        return std::env::temp_dir().join(format!("clx-test-{HISTORY_FILENAME}"));
    }
    dirs::config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("CapsLockX")
        .join(HISTORY_FILENAME)
}

fn load_persistent_history() -> Vec<Message> {
    let path = history_path();
    let data = match std::fs::read_to_string(&path) {
        Ok(d) => d,
        Err(_) => return Vec::new(),
    };
    let arr: Vec<serde_json::Value> = match serde_json::from_str(&data) {
        Ok(a) => a,
        Err(_) => return Vec::new(),
    };
    arr.iter()
        .filter_map(|v| {
            Some(Message {
                role: v["role"].as_str()?.to_string(),
                content: v["content"].as_str()?.to_string(),
            })
        })
        .collect()
}

fn save_persistent_history(messages: &[Message]) {
    let path = history_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    // Skip system prompt (index 0) when saving.
    let arr: Vec<serde_json::Value> = messages
        .iter()
        .filter(|m| m.role != "system")
        .map(|m| serde_json::json!({"role": m.role, "content": m.content}))
        .collect();
    let json = serde_json::to_string_pretty(&arr).unwrap_or_default();
    let _ = std::fs::write(path, json);
}

fn count_persistent_history() -> usize {
    load_persistent_history().len()
}

fn clear_persistent_history() {
    let _ = std::fs::remove_file(history_path());
}

fn load_keep_history_pref() -> bool {
    let path = dirs::config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("CapsLockX")
        .join("brainstorm_keep_history");
    path.exists()
}

fn save_keep_history_pref(keep: bool) {
    let path = dirs::config_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("CapsLockX")
        .join("brainstorm_keep_history");
    if keep {
        let _ = std::fs::write(&path, "1");
    } else {
        let _ = std::fs::remove_file(&path);
    }
}

impl BrainstormModule {
    pub fn new(platform: Arc<dyn Platform>, llm_api_key: String, llm_model: String) -> Self {
        // Resolving the LLM config talks to the network: it probes for an MLX
        // server on :8321 and asks Ollama which models it has. On this machine
        // that took 10.3 s — a dead localhost port costs ~4 s because `localhost`
        // resolves to ::1 first, and the Ollama query ~2 s even when it answers.
        //
        // This constructor runs before the keyboard hook is installed, so that
        // was 10.3 s of clx running and completely deaf after launch. It cannot
        // move to first use either: `start_turn` runs on the event-tap thread,
        // where the same wait would freeze the keyboard instead. So it happens
        // on a thread of its own and lands whenever it lands — long before
        // anyone presses CLX+B in practice.
        let llm_config: Arc<Mutex<Option<LlmConfig>>> = Arc::new(Mutex::new(None));
        let llm_resolving = Arc::new(AtomicBool::new(false));
        if !llm_api_key.is_empty() {
            llm_resolving.store(true, Ordering::Relaxed);
            let slot = Arc::clone(&llm_config);
            let done = Arc::clone(&llm_resolving);
            let key = llm_api_key.clone();
            let model = llm_model.clone();
            let spawned = std::thread::Builder::new()
                .name("clx-llm-config".into())
                .spawn(move || {
                    let resolved = LlmConfig::from_key_and_model(&key, &model);
                    let mut slot = slot.lock().unwrap();
                    // Do not clobber a config the user set in Preferences while
                    // we were still probing — theirs is newer than ours.
                    if slot.is_none() {
                        *slot = Some(resolved);
                    }
                    done.store(false, Ordering::Relaxed);
                });
            if spawned.is_err() {
                llm_resolving.store(false, Ordering::Relaxed);
            }
        }

        let keep = load_keep_history_pref();
        let mut history = vec![Message {
            role: "system".into(),
            content: SYSTEM_PROMPT.into(),
        }];
        // Load persistent history if preference is set.
        if keep {
            let saved = load_persistent_history();
            if !saved.is_empty() {
                history.extend(saved);
                eprintln!(
                    "[CLX] brainstorm: loaded {} saved history messages",
                    history.len() - 1
                );
            }
        }

        Self {
            platform,
            state: AtomicU8::new(STATE_IDLE),
            cancel: Arc::new(AtomicBool::new(false)),
            generation: AtomicU32::new(0),
            history: Mutex::new(history),
            last_response: Mutex::new(String::new()),
            llm_config,
            llm_resolving,
            keep_history: AtomicBool::new(keep),
        }
    }

    /// Hot-reload LLM config from preferences.
    pub fn update_llm_config(&self, api_key: &str, model: &str) {
        let new_config = if api_key.is_empty() {
            None
        } else {
            Some(LlmConfig::from_key_and_model(api_key, model))
        };
        // An explicit choice supersedes whatever the startup resolver finds, and
        // clearing the flag keeps the "not ready yet" message honest.
        self.llm_resolving.store(false, Ordering::Relaxed);
        *self.llm_config.lock().unwrap() = new_config;
        eprintln!("[CLX] brainstorm: LLM config hot-reloaded");
    }

    pub fn on_key_down(&self, key: KeyCode, mods: &Modifiers) -> bool {
        match key {
            KeyCode::B => {
                if mods.shift {
                    self.clear_history();
                } else {
                    self.start_turn();
                }
                true
            }
            KeyCode::Escape => {
                if self.state.load(Ordering::Relaxed) != STATE_IDLE {
                    self.dismiss();
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    pub fn on_key_up(&self, _key: KeyCode) -> bool {
        false
    }

    pub fn is_mapped_key(&self, key: KeyCode) -> bool {
        matches!(key, KeyCode::B)
    }

    fn clear_history(&self) {
        let mut hist = self.history.lock().unwrap();
        hist.truncate(1); // keep system prompt
        *self.last_response.lock().unwrap() = String::new();
        clear_persistent_history();
        self.platform
            .show_brainstorm_overlay("Chat history cleared.");
        self.state.store(STATE_DONE, Ordering::Relaxed);
        eprintln!("[CLX] brainstorm: history cleared (memory + disk)");
    }

    fn start_turn(&self) {
        let config = match self.llm_config.lock().unwrap().clone() {
            Some(c) => c,
            None => {
                self.platform.show_brainstorm_overlay(
                    if self.llm_resolving.load(Ordering::Relaxed) {
                        "Still looking for an LLM backend — try again in a moment."
                    } else {
                        "No LLM API key configured.\nSet one in Preferences → LLM → API Key."
                    },
                );
                self.state.store(STATE_DONE, Ordering::Relaxed);
                return;
            }
        };

        // Cancel any ongoing request and bump generation so old threads stop.
        self.cancel.store(true, Ordering::Relaxed);
        let gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;

        // Capture selected text NOW (on event tap thread) before focus changes.
        let selected_text = self.platform.get_selected_text();
        eprintln!(
            "[CLX] brainstorm: selected text via AX: {} chars",
            selected_text.len()
        );

        // Everything else on background thread.
        let platform = Arc::clone(&self.platform);
        let cancel = Arc::clone(&self.cancel);
        let history_ptr = &self.history as *const Mutex<Vec<Message>> as usize;
        let state_ptr = &self.state as *const AtomicU8 as usize;
        let last_resp_ptr = &self.last_response as *const Mutex<String> as usize;
        let keep_ptr = &self.keep_history as *const AtomicBool as usize;
        let gen_ptr = &self.generation as *const AtomicU32 as usize;

        std::thread::Builder::new()
            .name("clx-brainstorm".into())
            .spawn(move || {
                // Wait briefly for previous thread to observe cancel.
                std::thread::sleep(std::time::Duration::from_millis(50));

                let gen_ref = unsafe { &*(gen_ptr as *const AtomicU32) };
                // If generation advanced again, a newer turn superseded us.
                if gen_ref.load(Ordering::SeqCst) != gen {
                    return;
                }
                // Reset cancel for this turn.
                cancel.store(false, Ordering::SeqCst);

                let history_ref = unsafe { &*(history_ptr as *const Mutex<Vec<Message>>) };
                let state_ref = unsafe { &*(state_ptr as *const AtomicU8) };
                let last_resp_ref = unsafe { &*(last_resp_ptr as *const Mutex<String>) };
                let keep_ref = unsafe { &*(keep_ptr as *const AtomicBool) };

                agent_turn(
                    &platform,
                    &config,
                    &cancel,
                    history_ref,
                    state_ref,
                    last_resp_ref,
                    keep_ref,
                    &selected_text,
                );
            })
            .ok();
    }

    fn dismiss(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.state.store(STATE_IDLE, Ordering::Relaxed);
        self.platform.hide_brainstorm_overlay();
    }
}

/// Worst-case wait for the OS to service a synthetic Ctrl+C before we read the
/// clipboard. Also the fixed sleep on platforms without a sequence counter.
const CLIPBOARD_COPY_TIMEOUT_MS: u64 = 150;

/// Block until the clipboard sequence counter moves past `before` (the copy
/// landed), or `CLIPBOARD_COPY_TIMEOUT_MS` elapse (nothing selected, or the app
/// ignored the copy). Typically returns in 10–30 ms; the old fixed 150 ms sleep
/// was paid on every CLX+B whether or not a copy happened.
fn wait_for_clipboard_change(platform: &dyn Platform, before: Option<u64>) {
    let timeout = std::time::Duration::from_millis(CLIPBOARD_COPY_TIMEOUT_MS);
    let Some(before) = before else {
        std::thread::sleep(timeout);
        return;
    };
    let start = std::time::Instant::now();
    while start.elapsed() < timeout {
        if platform
            .clipboard_sequence()
            .is_some_and(|now| now != before)
        {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// One turn of the agent loop: prompt → LLM → response → update history.
fn agent_turn(
    platform: &Arc<dyn Platform>,
    config: &LlmConfig,
    cancel: &AtomicBool,
    history: &Mutex<Vec<Message>>,
    state: &AtomicU8,
    last_response: &Mutex<String>,
    keep_history: &AtomicBool,
    pre_selected: &str,
) {
    // 0a. In-process llama.cpp (LocalGguf): download the weight file on first
    //     use, streaming progress to the overlay. Guarded so a second Space+B
    //     while downloading doesn't kick off a duplicate fetch. After this the
    //     turn continues normally (prompt → generate) with the model resident.
    #[cfg(all(not(target_arch = "wasm32"), feature = "local-llm"))]
    if config.provider == crate::llm_client::LlmProvider::LocalGguf {
        let path = config.base_url.as_deref().unwrap_or(&config.model);
        if !std::path::Path::new(path).exists() {
            use std::sync::atomic::AtomicBool;
            static DOWNLOADING: AtomicBool = AtomicBool::new(false);
            if DOWNLOADING.swap(true, Ordering::SeqCst) {
                platform.show_brainstorm_overlay(
                    "Local model still downloading…\nPress Space+B again once it finishes.",
                );
                state.store(STATE_DONE, Ordering::Relaxed);
                return;
            }
            let hw = crate::local_llm::probe_hardware();
            let spec = crate::local_llm::recommend_gguf(&hw);
            platform.show_brainstorm_overlay(&format!(
                "Setting up local AI (first run)…\nDownloading {} — runs fully on your device.",
                spec.filename
            ));
            let mut last = 0u64;
            let result = crate::local_llm::download_gguf(&spec, &mut |done, total| {
                if total > 0 && (done.saturating_sub(last) > 25_000_000 || done == total) {
                    last = done;
                    platform.show_brainstorm_overlay(&format!(
                        "Downloading local model {}…\n{}%  ({} / {} MB)",
                        spec.filename,
                        done * 100 / total,
                        done / 1_000_000,
                        total / 1_000_000,
                    ));
                }
            });
            DOWNLOADING.store(false, Ordering::SeqCst);
            match result {
                Ok(_) => platform.show_brainstorm_overlay("Local AI ready. Loading model…"),
                Err(e) => {
                    eprintln!("[CLX] brainstorm: local gguf download failed: {e}");
                    platform.show_brainstorm_overlay(&format!(
                        "Local model download failed:\n{e}\n\nCheck your connection, then press Space+B to retry.",
                    ));
                    state.store(STATE_DONE, Ordering::Relaxed);
                    return;
                }
            }
        }
    }

    // 0b. Local-first readiness gate: if routed to a local model but the Ollama
    //    server isn't ready, open the setup wizard instead of failing later with
    //    a connection error. (Skipped on wasm, which has no local server.)
    #[cfg(not(target_arch = "wasm32"))]
    if config.provider == crate::llm_client::LlmProvider::Ollama
        && crate::local_llm::local_status() != crate::local_llm::LocalLlmStatus::Ready
    {
        eprintln!("[CLX] brainstorm: local AI not ready — opening setup");
        platform.show_brainstorm_overlay(
            "Local AI isn't ready yet.\nOpening setup… (install / start Ollama, then press Space+B again).",
        );
        platform.open_brainstorm_setup();
        state.store(STATE_DONE, Ordering::Relaxed);
        return;
    }

    // 1. Use pre-captured selected text (from event tap thread).
    //    Fall back to Cmd+C with clipboard save/restore if AX returned empty.
    let prefill = if !pre_selected.is_empty() {
        pre_selected.to_string()
    } else {
        // Save current clipboard, copy selection, read it, restore clipboard.
        let old_clipboard = platform.get_clipboard_text();
        let seq_before = platform.clipboard_sequence();
        platform.key_tap_cmd_or_ctrl(KeyCode::C);
        wait_for_clipboard_change(platform.as_ref(), seq_before);
        let selected = platform.get_clipboard_text();
        // Restore old clipboard if we actually got something new.
        if selected != old_clipboard && !old_clipboard.is_empty() {
            platform.set_clipboard_text(&old_clipboard);
        }
        selected
    };

    let hist_count = count_persistent_history();
    let keep_checked = keep_history.load(Ordering::Relaxed);

    // 2. Show prompt panel. The [KEEP:0/1] prefix carries checkbox state.
    let raw_input = match platform.show_prompt_input(
        "CapsLockX Brainstorm",
        &format!(
            "Chat with AI. Check 'Keep histories' to accumulate context. ({} saved)",
            hist_count
        ),
        &prefill,
    ) {
        Some(q) if !q.trim().is_empty() => q,
        _ => {
            eprintln!("[CLX] brainstorm: cancelled");
            return;
        }
    };

    // Parse [KEEP] prefix from checkbox.
    let (wants_keep, question) = if let Some(rest) = raw_input.strip_prefix("[KEEP]\n") {
        (true, rest.to_string())
    } else {
        (false, raw_input)
    };

    if question.trim().is_empty() {
        eprintln!("[CLX] brainstorm: empty question");
        return;
    }

    // Persist the checkbox preference.
    if wants_keep != keep_checked {
        keep_history.store(wants_keep, Ordering::Relaxed);
        save_keep_history_pref(wants_keep);
        eprintln!("[CLX] brainstorm: keep_history changed to {}", wants_keep);
    }

    // 3. Manage history based on checkbox.
    {
        let mut hist = history.lock().unwrap();
        if !wants_keep {
            // Not keeping → start fresh every time, clear saved file.
            hist.truncate(1);
            clear_persistent_history();
        }
        hist.push(Message {
            role: "user".into(),
            content: question.clone(),
        });

        let turns = hist.iter().filter(|m| m.role == "user").count();
        eprintln!(
            "[CLX] brainstorm: turn {} ({} chars, {} msgs, keep={})",
            turns,
            question.len(),
            hist.len(),
            wants_keep
        );
    }

    // 5. Stream LLM response.
    state.store(STATE_STREAMING, Ordering::Relaxed);
    platform.show_brainstorm_overlay("Thinking...");

    let mut messages = history.lock().unwrap().clone();
    let mut accumulated = String::new();
    let platform_clone = Arc::clone(platform);

    match agent_chat(
        config,
        &mut messages,
        &mut |token| {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            accumulated.push_str(token);

            let display = if accumulated.chars().count() > 2000 {
                let chars: Vec<char> = accumulated.chars().collect();
                let start = chars.len().saturating_sub(1500);
                format!("...{}", chars[start..].iter().collect::<String>())
            } else {
                accumulated.clone()
            };
            platform.show_brainstorm_overlay(&display);
        },
        &mut |status| {
            // Show tool execution status.
            platform_clone.show_brainstorm_overlay(&format!("🔧 {}", status));
        },
    ) {
        Ok(final_text) => {
            let response = if final_text.is_empty() {
                accumulated
            } else {
                final_text
            };
            if !response.is_empty() {
                // Update history with full conversation (includes tool calls/results).
                *history.lock().unwrap() = messages;

                // Trim if too long.
                {
                    let mut hist = history.lock().unwrap();
                    if hist.len() > 42 {
                        let system = hist[0].clone();
                        let tail: Vec<Message> = hist[hist.len() - 40..].to_vec();
                        *hist = vec![system];
                        hist.extend(tail);
                    }
                }

                // Save to persistent file if keep_history is on.
                if keep_history.load(Ordering::Relaxed) {
                    let hist = history.lock().unwrap();
                    save_persistent_history(&hist);
                    eprintln!(
                        "[CLX] brainstorm: saved {} messages to history file",
                        hist.len() - 1
                    );
                }

                platform.set_clipboard_text(&response);
                *last_response.lock().unwrap() = response.clone();
                let keep = keep_history.load(Ordering::Relaxed);
                let saved = if keep { count_persistent_history() } else { 0 };
                platform.show_brainstorm_overlay(&format!(
                    "{}\n\n— Copied. Space+B to continue. {}",
                    response,
                    if keep {
                        format!("({} history records saved)", saved)
                    } else {
                        "ESC to dismiss.".to_string()
                    }
                ));
                eprintln!("[CLX] brainstorm: response {} chars", response.len());

                // TTS: speak the response aloud.
                // Detect language from response content.
                let lang = if response.chars().any(|c| {
                    ('\u{3040}'..='\u{30FF}').contains(&c)
                        || ('\u{4E00}'..='\u{9FFF}').contains(&c)
                            && ('\u{3040}'..='\u{309F}').contains(&c)
                }) {
                    "ja"
                } else if response
                    .chars()
                    .any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c))
                {
                    "zh"
                } else if response
                    .chars()
                    .any(|c| ('\u{AC00}'..='\u{D7AF}').contains(&c))
                {
                    "ko"
                } else {
                    "en"
                };
                // Read API keys from config for TTS.
                let tts_gemini_key = config.api_key.clone();
                let tts_text = response.clone();
                std::thread::spawn(move || {
                    if let Err(e) = crate::tts::speak(&tts_text, lang, "", &tts_gemini_key, "") {
                        eprintln!("[CLX] brainstorm tts: {}", e);
                    }
                });
            }
        }
        Err(e) => {
            eprintln!("[CLX] brainstorm: error: {}", e);
            history.lock().unwrap().pop();

            let msg = if e.contains("401") || e.contains("403") {
                "Error: Invalid API key. Check Preferences → LLM → API Key.".to_string()
            } else if e.contains("429") {
                "Error: Rate limited. Please wait.".to_string()
            } else {
                format!("Error: {}", e)
            };
            platform.show_brainstorm_overlay(&msg);
        }
    }

    state.store(STATE_DONE, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_platform::{Call, MockPlatform};

    fn make_module(api_key: &str) -> (BrainstormModule, Arc<MockPlatform>) {
        let mock = Arc::new(MockPlatform::new());
        let m = BrainstormModule::new(
            mock.clone() as Arc<dyn Platform>,
            api_key.to_string(),
            "gemini-2.0-flash".to_string(),
        );
        (m, mock)
    }

    #[test]
    fn is_mapped_key_only_b() {
        let (m, _mock) = make_module("");
        assert!(m.is_mapped_key(KeyCode::B));
        assert!(!m.is_mapped_key(KeyCode::A));
        assert!(!m.is_mapped_key(KeyCode::Escape));
        assert!(!m.is_mapped_key(KeyCode::M));
        assert!(!m.is_mapped_key(KeyCode::Space));
    }

    #[test]
    fn on_key_up_always_false() {
        let (m, _mock) = make_module("");
        assert!(!m.on_key_up(KeyCode::B));
        assert!(!m.on_key_up(KeyCode::A));
        assert!(!m.on_key_up(KeyCode::Escape));
    }

    #[test]
    fn on_key_down_unmapped_returns_false() {
        let (m, mock) = make_module("");
        let mods = Modifiers::default();
        assert!(!m.on_key_down(KeyCode::A, &mods));
        assert!(!m.on_key_down(KeyCode::Space, &mods));
        assert!(!m.on_key_down(KeyCode::M, &mods));
        assert_eq!(mock.calls().len(), 0);
    }

    #[test]
    fn on_key_down_b_no_api_key_shows_error_overlay() {
        let (m, mock) = make_module("");
        let mods = Modifiers::default();
        assert!(m.on_key_down(KeyCode::B, &mods));
        let calls = mock.calls();
        assert!(calls
            .iter()
            .any(|c| matches!(c, Call::ShowBrainstormOverlay(s) if s.contains("No LLM API key"))));
        assert_eq!(m.state.load(Ordering::Relaxed), STATE_DONE);
    }

    #[test]
    fn on_key_down_shift_b_clears_history() {
        let (m, mock) = make_module("");
        {
            let mut h = m.history.lock().unwrap();
            h.push(Message {
                role: "user".into(),
                content: "old".into(),
            });
            h.push(Message {
                role: "assistant".into(),
                content: "reply".into(),
            });
        }
        *m.last_response.lock().unwrap() = "something".into();
        let mods = Modifiers {
            shift: true,
            ..Default::default()
        };
        assert!(m.on_key_down(KeyCode::B, &mods));
        assert_eq!(m.history.lock().unwrap().len(), 1);
        assert_eq!(m.last_response.lock().unwrap().as_str(), "");
        assert_eq!(m.state.load(Ordering::Relaxed), STATE_DONE);
        let calls = mock.calls();
        assert!(calls
            .iter()
            .any(|c| matches!(c, Call::ShowBrainstormOverlay(s) if s.contains("cleared"))));
    }

    #[test]
    fn escape_when_idle_returns_false() {
        let (m, mock) = make_module("");
        let mods = Modifiers::default();
        assert_eq!(m.state.load(Ordering::Relaxed), STATE_IDLE);
        assert!(!m.on_key_down(KeyCode::Escape, &mods));
        assert_eq!(mock.calls().len(), 0);
    }

    #[test]
    fn escape_when_streaming_dismisses() {
        let (m, mock) = make_module("");
        m.state.store(STATE_STREAMING, Ordering::Relaxed);
        let mods = Modifiers::default();
        assert!(m.on_key_down(KeyCode::Escape, &mods));
        assert_eq!(m.state.load(Ordering::Relaxed), STATE_IDLE);
        assert!(m.cancel.load(Ordering::Relaxed));
        let calls = mock.calls();
        assert!(calls
            .iter()
            .any(|c| matches!(c, Call::HideBrainstormOverlay)));
    }

    #[test]
    fn escape_when_done_dismisses() {
        let (m, mock) = make_module("");
        m.state.store(STATE_DONE, Ordering::Relaxed);
        let mods = Modifiers::default();
        assert!(m.on_key_down(KeyCode::Escape, &mods));
        assert_eq!(m.state.load(Ordering::Relaxed), STATE_IDLE);
        let calls = mock.calls();
        assert!(calls
            .iter()
            .any(|c| matches!(c, Call::HideBrainstormOverlay)));
    }

    #[test]
    fn update_llm_config_to_some() {
        let (m, _mock) = make_module("");
        assert!(m.llm_config.lock().unwrap().is_none());
        m.update_llm_config("test-key", "gemini-2.0-flash");
        assert!(m.llm_config.lock().unwrap().is_some());
    }

    /// Block until the background resolver has filled the config in.
    ///
    /// `new` no longer resolves it inline — that cost 10 s of deaf startup; see
    /// the comment there. These tests use a Gemini-shaped model, which resolves
    /// without touching the network, so the wait is over almost immediately.
    fn await_llm_config(m: &BrainstormModule) -> bool {
        for _ in 0..200 {
            if m.llm_config.lock().unwrap().is_some() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        false
    }

    #[test]
    fn update_llm_config_to_none() {
        let (m, _mock) = make_module("initial-key");
        assert!(await_llm_config(&m));
        m.update_llm_config("", "gemini-2.0-flash");
        assert!(m.llm_config.lock().unwrap().is_none());
    }

    #[test]
    fn new_with_api_key_initializes_config() {
        let (m, _mock) = make_module("some-key");
        assert!(await_llm_config(&m), "resolver never produced a config");
        assert_eq!(m.history.lock().unwrap().len(), 1);
        assert_eq!(m.history.lock().unwrap()[0].role, "system");
    }

    /// The point of the change: constructing the module must not wait on the
    /// network, because it happens before the keyboard hook is installed.
    #[test]
    fn new_does_not_block_on_resolving_the_llm_backend() {
        let started = std::time::Instant::now();
        let (_m, _mock) = make_module("some-key");
        assert!(
            started.elapsed() < std::time::Duration::from_millis(200),
            "BrainstormModule::new blocked for {} ms",
            started.elapsed().as_millis()
        );
    }

    /// An explicit choice from Preferences must win over whatever the startup
    /// resolver finds, however the two race.
    #[test]
    fn an_explicit_config_is_not_clobbered_by_the_resolver() {
        let (m, _mock) = make_module("initial-key");
        m.update_llm_config("sk-ant-explicit", "claude-opus-4-20250514");
        std::thread::sleep(std::time::Duration::from_millis(300));
        let got = m.llm_config.lock().unwrap().clone().expect("config");
        assert_eq!(got.api_key, "sk-ant-explicit");
    }

    #[test]
    fn generation_counter_starts_zero() {
        let (m, _mock) = make_module("");
        assert_eq!(m.generation.load(Ordering::Relaxed), 0);
    }
}
