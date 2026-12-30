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
use std::time::Duration;

use crate::access::Access;
use crate::hit::Hit;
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

/// x, y, width, height, in the points that [`Platform::mouse_move_to`] takes.
pub type Area = (i32, i32, i32, i32);

/// What is in both.
pub fn common(a: Area, b: Area) -> Option<Area> {
    let end = |at: i32, size: i32| at.saturating_add(size);
    let (x, y) = (a.0.max(b.0), a.1.max(b.1));
    let right = end(a.0, a.2).min(end(b.0, b.2));
    let bottom = end(a.1, a.3).min(end(b.1, b.3));
    (right > x && bottom > y).then(|| (x, y, right - x, bottom - y))
}

/// The smallest area with both in it.
pub fn around(a: Area, b: Area) -> Area {
    let end = |at: i32, size: i32| at.saturating_add(size);
    let (x, y) = (a.0.min(b.0), a.1.min(b.1));
    let right = end(a.0, a.2).max(end(b.0, b.2));
    let bottom = end(a.1, a.3).max(end(b.1, b.3));
    (x, y, right.saturating_sub(x), bottom.saturating_sub(y))
}

/// The window in front, for a picture of it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Front {
    /// Other names of the program, if it has some.
    pub also: Vec<String>,
    /// What the system calls it by.
    pub id: u64,
    pub app: String,
    pub title: String,
    /// With the menus and lists that are open on it.
    pub area: Area,
}

/// What a picture is taken of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scene<'a> {
    /// Only this window, whatever else lies on it.
    Window(&'a Front),
    /// Everything that is on the screen.
    Screen,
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

const NO_SIGHT: &str = "not_supported: reading the screen is not available on this platform";

/// The key for a character on a US keyboard, and whether it needs Shift.
pub fn typed_key(ch: char) -> Option<(KeyCode, bool)> {
    const SHIFTED: [&str; 2] = ["!@#$%^&*()_+{}|<>?:\"~", "1234567890-=[]\\,./;'`"];
    let key = |ch: char| match ch {
        ';' | '\'' | '`' => Some(KeyCode::Char(ch)),
        _ => KeyCode::from_char(ch),
    };
    let plain = match ch {
        ' ' => KeyCode::Space,
        '\n' => KeyCode::Enter,
        '\t' => KeyCode::Tab,
        _ => match SHIFTED[0].find(ch) {
            Some(at) => return Some((key(SHIFTED[1].as_bytes()[at].into())?, true)),
            None => return Some((key(ch)?, ch.is_ascii_uppercase())),
        },
    };
    Some((plain, false))
}

/// Why no key was tapped for this character. `held`: something else was to be held as well.
/// `can_type`: it could be typed as a text.
pub fn no_key_gives(ch: char, held: bool, can_type: bool) -> String {
    let more = match (held, can_type, ch) {
        (true, ..) => " while the others are held".into(),
        (_, false, _) => String::new(),
        (_, _, '"' | '\\') => format!("; to type it: `k \"\\{ch}\"`"),
        _ => format!("; to type it: `k \"{ch}\"`"),
    };
    format!("not_supported: no key of this keyboard layout gives `{ch}`{more}")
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
    ///
    /// A key that is named after a character is the one that gives this character in the
    /// keyboard layout of the user, with Shift if it takes that. The default knows only a US
    /// keyboard.
    fn key_tap_with_mods(&self, key: KeyCode, mods: &[KeyCode], n: i32) {
        let (key, shift) = match key {
            KeyCode::Char(ch) => typed_key(ch).unwrap_or((key, false)),
            key => (key, false),
        };
        let shift = (shift && !mods.contains(&KeyCode::LShift)).then_some(KeyCode::LShift);
        for m in mods.iter().chain(&shift) {
            self.key_down(*m);
        }
        self.key_tap_n(key, n);
        for m in shift.iter().chain(mods.iter().rev()) {
            self.key_up(*m);
        }
    }

    /// Whether [`Platform::key_tap_with_mods`] does what is meant. Asked before anything is
    /// done.
    fn can_tap(&self, key: KeyCode, mods: &[KeyCode]) -> Result<(), String> {
        match key {
            KeyCode::Char(ch) if typed_key(ch).is_none() => {
                let can_type = self.can_type(&ch.to_string()).is_ok();
                Err(no_key_gives(ch, !mods.is_empty(), can_type))
            }
            _ => Ok(()),
        }
    }

    /// After every key and click of a script. Where programs lose what comes faster than they
    /// read, it takes a moment.
    fn let_them_read(&self) {}
    /// Before a script presses a button, but not in the middle of a double click. A program can show
    /// something that gives way to the pointer, as a browser does with the address of a link, and
    /// that takes a moment. And two clicks that were not meant as a double click must not become one.
    fn ready_to_press(&self) {}
    /// Whether the system lets clx press a button over what is under the pointer, or turn the wheel
    /// there. It would not say so afterwards.
    fn can_point_here(&self) -> Result<(), String> {
        Ok(())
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
    /// The window that [`Platform::read_tree`] reads.
    fn front(&self) -> Result<Front, String> {
        Err(NO_SIGHT.into())
    }
    /// The screen with the front window on it, or else the main one.
    fn screen(&self) -> Result<Area, String> {
        Err(NO_SIGHT.into())
    }
    /// Texts that can be seen in `area`, as a list in JSON.
    fn read_ocr(&self, _of: Scene, _area: Area) -> Result<serde_json::Value, String> {
        Err(NO_SIGHT.into())
    }
    /// `area` as a PNG in base64, with one pixel for each point.
    fn picture(&self, _of: Scene, _area: Area) -> Result<String, String> {
        Err(NO_SIGHT.into())
    }
    /// Tell the user that a program has taken a picture of `area`, without being in the next.
    fn show_taken(&self, _area: Area) {}
    /// Some words for so long, without taking the focus.
    fn show_note(&self, _text: &str, _time: Duration) -> Result<(), String> {
        Err("not_supported: clx cannot show anything on this system yet".into())
    }
    /// Show how to connect an agent to `clx-do`. `may_close`: or close that again, if it is in
    /// front. Not on the thread of the keys.
    fn introduce_agents(&self, _may_close: bool) {}
    /// Controls and texts of the front window, from accessibility, as one JSON
    /// object. `beyond`: also what is scrolled out of view.
    fn read_tree(&self, _beyond: bool) -> Result<String, String> {
        Err(NO_SIGHT.into())
    }
    /// What gets a click at a point of a page, when what [`Platform::read_tree`] calls `id` is
    /// meant.
    fn hit(&self, _id: &str, _x: i32, _y: i32) -> Result<Hit, String> {
        Err(NO_SIGHT.into())
    }
    /// Asks a program to scroll what [`Platform::read_tree`] calls `id` into view.
    fn reveal(&self, _id: &str) -> Result<(), String> {
        Err(NO_SIGHT.into())
    }
    /// Takes the entry of an open list that is called `id` there, wherever it is.
    fn pick(&self, _id: &str) -> Result<(), String> {
        Err(NO_SIGHT.into())
    }
    /// The windows on this desktop, from front to back.
    fn windows(&self) -> Result<Vec<Front>, String> {
        Err(NO_SIGHT.into())
    }
    /// Brings one of them to the front. That can take a moment longer than this.
    fn bring_to_front(&self, _window: &Front) -> Result<(), String> {
        Ok(())
    }
    /// Whether it is in front, also if clx may not read it.
    fn is_in_front(&self, window: &Front) -> bool {
        self.front().is_ok_and(|front| front.id == window.id)
    }
    /// Brings a program to the front, and starts it if it does not run. That takes longer
    /// than this, and what this returns says whether it is there.
    fn open_app(&self, _name: &str) -> Result<Box<dyn Fn() -> bool>, String> {
        Err("not_supported: clx cannot start programs on this system yet".into())
    }
    /// Whether the user lets programs do `what` through `clx-do`. Asked for every line, so
    /// that a change counts at once.
    fn allows(&self, _what: Access) -> Result<(), String> {
        Err("not_supported: `clx-do` is not available on this platform".into())
    }
    /// Whether the system lets clx do it, as far as one can tell without trying.
    fn able(&self, _what: Access) -> Result<(), String> {
        Ok(())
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

    /// Types what a script says. A new line is the key, because browsers ignore one that comes
    /// as a character.
    fn type_lines(&self, text: &str) {
        for (nth, line) in text.split('\n').enumerate() {
            if nth > 0 {
                self.key_tap_with_mods(KeyCode::Enter, &[], 1);
            }
            if !line.is_empty() {
                self.type_text(line);
            }
        }
    }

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

    /// Type a string of text at the current cursor position.
    /// Default implementation maps ASCII characters to key taps.
    /// Platform adapters can override with native text input (e.g. CGEvent
    /// unicode strings, SendInput with KEYEVENTF_UNICODE, etc.).
    fn type_text(&self, text: &str) {
        for (key, shift) in text.chars().filter_map(typed_key) {
            match shift {
                true => self.key_tap_shifted(key),
                false => self.key_tap(key),
            }
        }
    }

    /// Whether [`Platform::type_text`] types all of `text`. An adapter that types any
    /// character says so.
    fn can_type(&self, text: &str) -> Result<(), String> {
        match text.chars().find(|ch| typed_key(*ch).is_none()) {
            Some(ch) => Err(format!("not_supported: there is no key for {ch:?} here")),
            None => Ok(()),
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
