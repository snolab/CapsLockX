/// The interface that every platform adapter must implement.
///
/// # Adapter responsibilities
///
/// | Platform | Hook mechanism | Suppression | Output |
/// |----------|---------------|-------------|--------|
/// | Windows  | `WH_KEYBOARD_LL` or `RegisterHotKey` | return non-zero from hook proc | `SendInput` |
/// | macOS    | `CGEventTap` | consume event | `CGEventPost` |
/// | Linux    | `evdev` / `XGrabKey` / `uinput` | drop / remap event | `uinput` write |
/// | Browser  | `window.addEventListener('keydown', …)` (WASM) | `event.preventDefault()` | `dispatchEvent(new KeyboardEvent(…))` |
/// | Android  | `InputMethodService` / `AccessibilityService` | consume | `performGlobalAction` / inject |
///
/// Window-management methods have no-op default implementations so adapters
/// that don't support them (e.g. browser) compile without changes.
use crate::key_code::KeyCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrangeMode {
    Stacked,
    SideBySide,
}

/// System audio capture stream (returned by Platform::start_system_audio).
pub trait SystemAudioStream: Send {
    fn take_samples(&self) -> Vec<f32>;
    fn stop(&self);
    fn sample_rate(&self) -> u32;
}

/// Menu bar / tray icon state for voice features.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PttTrayState {
    Idle,
    Recording,
    Processing,
    NoteMode,
}

pub trait Platform: Send + Sync + 'static {
    // ── Keyboard output ───────────────────────────────────────────────────────

    fn key_down(&self, key: KeyCode);
    fn key_up(&self, key: KeyCode);

    /// Press and immediately release a key.
    fn key_tap(&self, key: KeyCode) {
        self.key_down(key);
        self.key_up(key);
    }

    /// System key-repeat interval in milliseconds, if the platform exposes
    /// one. Used by the Space hold-to-repeat fallback. `None` → engine uses
    /// its own default.
    fn system_key_repeat_ms(&self) -> Option<u64> {
        None
    }

    /// Press a key `n` times (clamped to 128).
    fn key_tap_n(&self, key: KeyCode, n: i32) {
        for _ in 0..n.clamp(0, 128) {
            self.key_tap(key);
        }
    }

    /// Shift+key.
    fn key_tap_shifted(&self, key: KeyCode) {
        self.key_down(KeyCode::LShift);
        self.key_tap(key);
        self.key_up(KeyCode::LShift);
    }

    /// Shift+key, repeated `n` times.
    fn key_tap_shifted_n(&self, key: KeyCode, n: i32) {
        for _ in 0..n.clamp(0, 32) {
            self.key_tap_shifted(key);
        }
    }

    /// Cmd+key on macOS, Ctrl+key on Windows/Linux (e.g. close-tab, copy, paste).
    fn key_tap_cmd_or_ctrl(&self, key: KeyCode) {
        self.key_down(KeyCode::LCtrl);
        self.key_tap(key);
        self.key_up(KeyCode::LCtrl);
    }

    /// Extended key tap (platform-specific; default forwards to `key_tap`).
    /// Windows adapter overrides this to add `KEYEVENTF_EXTENDEDKEY` for
    /// media/volume keys.
    fn key_tap_extended(&self, key: KeyCode) {
        self.key_tap(key);
    }

    /// Tap multiple keys while holding a modifier, all in one atomic SendInput
    /// call to avoid phantom key-up events between separate SendInput calls.
    /// Default implementation falls back to individual calls.
    fn key_tap_n_with_mod(&self, mod_key: KeyCode, key: KeyCode, n: i32) {
        self.key_down(mod_key);
        self.key_tap_n(key, n);
        self.key_up(mod_key);
    }

    /// Query physical key state (e.g. for Shift).  Default uses the tracked
    /// state in ClxState; Windows adapter overrides with GetAsyncKeyState.
    fn is_key_physically_down(&self, _key: KeyCode) -> bool {
        false
    }

    /// Tap a key with multiple modifier flags applied atomically.
    /// On macOS, modifier flags must be embedded in the CGEvent itself;
    /// separate key_down(Shift) + key_tap(Arrow) doesn't work.
    /// Default implementation falls back to key_down/key_tap/key_up.
    fn key_tap_with_mods(&self, key: KeyCode, mods: &[KeyCode], n: i32) {
        for m in mods {
            self.key_down(*m);
        }
        self.key_tap_n(key, n);
        for m in mods.iter().rev() {
            self.key_up(*m);
        }
    }

    // ── Mouse output ──────────────────────────────────────────────────────────

    fn mouse_move(&self, dx: i32, dy: i32);
    /// Move the pointer to a screen point (logical points on macOS, pixels
    /// elsewhere; origin top-left of the primary display), clamped to the
    /// displays. By the time this returns, [`Platform::cursor_pos`] and a
    /// following click see the new position. `false` if it did not happen.
    fn mouse_move_to(&self, _x: i32, _y: i32) -> bool {
        false
    }
    /// `mouse_move` for scripts: returns once the move has landed, so that
    /// moves in a row add up. `mouse_move` itself must not wait, because the
    /// physics ticker calls it every frame.
    fn mouse_move_by(&self, dx: i32, dy: i32) {
        self.mouse_move(dx, dy);
    }
    /// Where the pointer is, in the coordinates `mouse_move_to` takes.
    fn cursor_pos(&self) -> Option<(i32, i32)> {
        None
    }
    /// Texts in the front window, or in a region (x, y, width, height), as
    /// one JSON object.
    fn read_ocr(&self, _region: Option<(i32, i32, i32, i32)>) -> Result<String, String> {
        Err("reading the screen is not available on this platform".into())
    }
    /// Controls and texts of the front window, from accessibility, as one JSON
    /// object.
    fn read_tree(&self) -> Result<String, String> {
        Err("reading the screen is not available on this platform".into())
    }
    fn scroll_v(&self, delta: i32);
    fn scroll_h(&self, delta: i32);
    /// Press or release a button where the pointer is. Movements posted while
    /// a button is down must reach applications as a drag.
    fn mouse_button(&self, button: MouseButton, pressed: bool);
    /// Whether a button is down, whoever pressed it. `None` if unknown.
    fn mouse_button_is_down(&self, _button: MouseButton) -> Option<bool> {
        None
    }
    /// Where [`Platform::mouse_move_to`] would really put the pointer.
    fn clamp_to_screens(&self, x: i32, y: i32) -> (i32, i32) {
        (x, y)
    }

    // ── Window management (optional, default = no-op) ─────────────────────────

    fn cycle_windows(&self, _dir: i32) {}
    fn arrange_windows(&self, _mode: ArrangeMode) {}
    /// Persist the current arrange preference without blocking the input hook.
    fn arrange_preference_changed(&self) {}
    fn close_tab(&self) {}
    fn close_window(&self) {}
    fn kill_window(&self) {}
    fn set_window_transparent(&self, _alpha: u8) {}
    fn restore_window(&self) {}
    fn toggle_window_topmost(&self) {}

    /// Does the foreground window swallow the keyboard wholesale?
    ///
    /// A remote-desktop or VM console session forwards every keystroke to the
    /// guest, so once focus lands there CLX receives nothing more — including
    /// the key-up for whatever gesture carried us in. Unlike a ghost or an
    /// unresponsive window, this is a *legitimate destination*: the user means
    /// to arrive there. So it is not hidden from cycling; the gesture simply
    /// ends on arrival.
    fn foreground_captures_input(&self) -> bool {
        false
    }

    /// Called when a physics model had to stop itself because the key-up was
    /// never delivered — i.e. we can prove the input pipe went silent while a
    /// key was still latched. The adapter uses it to work out *why* (an
    /// elevated foreground window, a DWM Ghost) and tell the user, since from
    /// their side clx has simply stopped responding.
    fn on_input_lost(&self) {}

    /// Push the focused window to the bottom of the Z-order and hand focus to
    /// the shell, without minimizing it. The escape hatch from a full-screen
    /// RDP / VM window that is swallowing every keystroke — see
    /// `modules::rdp_escape`.
    fn send_active_window_to_back(&self) {}

    // ── Virtual desktop (optional, default = no-op) ────────────────────────────

    /// Switch to virtual desktop by 1-based index.
    fn switch_to_desktop(&self, _idx: u32) {}
    /// Move the active window to virtual desktop by 1-based index, then follow.
    fn move_window_to_desktop(&self, _idx: u32) {}

    // ── Text input (optional, default uses key_tap per character) ──────────

    /// Type a string of text at the current cursor position.
    /// Default implementation maps ASCII characters to key taps.
    /// Platform adapters can override with native text input (e.g. CGEvent
    /// unicode strings, SendInput with KEYEVENTF_UNICODE, etc.).
    /// A character that stays down until [`Platform::text_up`]. Where that is not
    /// possible, all of it happens here.
    fn text_down(&self, one: &str) {
        self.type_text(one);
    }
    fn text_up(&self, _one: &str) {}

    /// The same for a key with modifiers.
    fn combo_down(&self, key: KeyCode, mods: &[KeyCode]) {
        self.key_tap_with_mods(key, mods, 1);
    }
    fn combo_up(&self, _key: KeyCode, _mods: &[KeyCode]) {}

    fn type_text(&self, text: &str) {
        for ch in text.chars() {
            let needs_shift = ch.is_ascii_uppercase()
                || matches!(
                    ch,
                    '!' | '@'
                        | '#'
                        | '$'
                        | '%'
                        | '^'
                        | '&'
                        | '*'
                        | '('
                        | ')'
                        | '_'
                        | '+'
                        | '{'
                        | '}'
                        | '|'
                        | ':'
                        | '"'
                        | '<'
                        | '>'
                        | '?'
                        | '~'
                );
            let key = match ch.to_ascii_lowercase() {
                'a' => Some(KeyCode::A),
                'b' => Some(KeyCode::B),
                'c' => Some(KeyCode::C),
                'd' => Some(KeyCode::D),
                'e' => Some(KeyCode::E),
                'f' => Some(KeyCode::F),
                'g' => Some(KeyCode::G),
                'h' => Some(KeyCode::H),
                'i' => Some(KeyCode::I),
                'j' => Some(KeyCode::J),
                'k' => Some(KeyCode::K),
                'l' => Some(KeyCode::L),
                'm' => Some(KeyCode::M),
                'n' => Some(KeyCode::N),
                'o' => Some(KeyCode::O),
                'p' => Some(KeyCode::P),
                'q' => Some(KeyCode::Q),
                'r' => Some(KeyCode::R),
                's' => Some(KeyCode::S),
                't' => Some(KeyCode::T),
                'u' => Some(KeyCode::U),
                'v' => Some(KeyCode::V),
                'w' => Some(KeyCode::W),
                'x' => Some(KeyCode::X),
                'y' => Some(KeyCode::Y),
                'z' => Some(KeyCode::Z),
                '0' | ')' => Some(KeyCode::D0),
                '1' | '!' => Some(KeyCode::D1),
                '2' | '@' => Some(KeyCode::D2),
                '3' | '#' => Some(KeyCode::D3),
                '4' | '$' => Some(KeyCode::D4),
                '5' | '%' => Some(KeyCode::D5),
                '6' | '^' => Some(KeyCode::D6),
                '7' | '&' => Some(KeyCode::D7),
                '8' | '*' => Some(KeyCode::D8),
                '9' | '(' => Some(KeyCode::D9),
                ' ' => Some(KeyCode::Space),
                '\n' => Some(KeyCode::Enter),
                '\t' => Some(KeyCode::Tab),
                '.' | '>' => Some(KeyCode::Period),
                '[' | '{' => Some(KeyCode::BracketLeft),
                ']' | '}' => Some(KeyCode::BracketRight),
                '\\' | '|' => Some(KeyCode::Backslash),
                _ => None,
            };
            if let Some(k) = key {
                if needs_shift {
                    self.key_tap_shifted(k);
                } else {
                    self.key_tap(k);
                }
            }
            // Characters without a KeyCode mapping are silently skipped.
            // Platform adapters should override type_text for full Unicode support.
        }
    }

    // ── Voice overlay (optional, default = no-op) ─────────────────────────────

    /// Start capturing system audio. Returns a boxed trait with take_samples()/stop().
    fn start_system_audio(&self) -> Option<Box<dyn SystemAudioStream>> {
        None
    }

    /// Start capturing mic with echo cancellation (AEC).
    /// Returns a boxed trait with take_samples()/stop()/sample_rate().
    /// Default returns None (falls back to cpal AudioCapture).
    fn start_aec_mic(&self) -> Option<Box<dyn SystemAudioStream>> {
        None
    }

    fn open_preferences(&self) {}
    fn show_voice_overlay(&self) {}
    fn hide_voice_overlay(&self) {}
    fn update_voice_overlay(
        &self,
        _mic_levels: &[f32],
        _mic_vad: bool,
        _sys_levels: &[f32],
        _sys_vad: bool,
    ) {
    }
    fn update_voice_subtitle(&self, _text: &str) {}
    /// Update only the translation lane of the voice overlay (line 2).
    /// Independent from `update_voice_subtitle` — partial/final transcripts
    /// don't touch this, and a new transcript doesn't clear the last
    /// completed translation. The translation stays sticky until a new one
    /// arrives, so the user can keep reading it while speaking the next
    /// utterance. Pass empty `&str` to explicitly clear.
    fn update_voice_subtitle_translation(&self, _translation: &str) {}
    /// Update the menu bar tray icon to reflect PTT / voice state.
    fn set_ptt_tray_state(&self, _state: PttTrayState) {}

    /// Whether process `pid` has a window on any desktop, or its menu open. Used to
    /// avoid quitting the otoji tray while it's in use.
    /// Default `false` on platforms that can't tell.
    fn pid_has_window(&self, _pid: i32) -> bool {
        false
    }

    /// Fire a brief haptic tap on the trackpad (Taptic Engine), e.g. to signal
    /// "mic is ready, start speaking". Default no-op on platforms without one.
    fn haptic_feedback(&self) {}

    // ── Brainstorm overlay (optional, default = no-op) ─────────────────────

    /// Get selected text via accessibility API (no clipboard change).
    fn get_selected_text(&self) -> String {
        String::new()
    }
    /// Get clipboard text content.
    fn get_clipboard_text(&self) -> String {
        String::new()
    }
    /// Set clipboard text content.
    fn set_clipboard_text(&self, _text: &str) {}
    /// Cheap monotonic counter that changes whenever the clipboard contents do
    /// (Windows `GetClipboardSequenceNumber`, macOS `changeCount`). Lets a
    /// "Ctrl+C then read" round-trip poll for the copy to land instead of
    /// sleeping a fixed worst-case interval. `None` = unsupported, caller sleeps.
    fn clipboard_sequence(&self) -> Option<u64> {
        None
    }
    /// Show brainstorm floating overlay with streaming text.
    fn show_brainstorm_overlay(&self, _text: &str) {}
    /// Hide brainstorm overlay.
    fn hide_brainstorm_overlay(&self) {}
    /// Show a prompt input dialog. Returns the user's input, or None if cancelled.
    /// `prefill` is shown in the text field (e.g., clipboard content).
    fn show_prompt_input(&self, _title: &str, _message: &str, _prefill: &str) -> Option<String> {
        None
    }
    /// Open the first-run local-AI setup wizard (install/start Ollama, pull a
    /// model). Called by the brainstorm module when local-first is enabled but
    /// the local server isn't ready. Default no-op (platforms without a wizard
    /// just surface the connection error instead).
    fn open_brainstorm_setup(&self) {}

    // ── Keyboard layout HUD (optional, default = no-op) ────────────────────

    /// Toggle the keyboard layout HUD overlay (shows CLX hotkey map).
    fn toggle_keyboard_layout_hud(&self) {}

    // ── System appearance (optional, default = no-op) ──────────────────────

    /// Flip the OS-wide light/dark appearance. Must return immediately —
    /// implementations run the actual switch off the hook thread.
    fn toggle_dark_mode(&self) {}

    // ── Lifecycle (optional, default = no-op) ────────────────────────────────

    /// Restart the entire application (spawn new instance, exit current).
    fn restart(&self) {}
}
