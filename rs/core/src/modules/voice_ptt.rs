//! Push-to-talk voice input — event-driven via otoji subprocess.
//!
//! All STT runs in the otoji process. CLX sends SIGUSR1/SIGUSR2 to otoji
//! to mark PTT segment boundaries. Otoji emits `ptt_partial` and `ptt_final`
//! JSON events which the otoji reader thread dispatches to PttSession.
//!
//! Visual feedback at cursor (tail glyph):
//!   `.`       mic stream starting (otoji not ready yet)
//!   `-`       mic ready, VAD silent (no voice detected)
//!   `~`       VAD detected voice (mic hearing you)
//!   `text~`   partial transcription streaming — body + VAD tail
//!   `text…`   polish in flight (after release, before upgrade)
//!   `text`    final, polished, committed (no tail)
//!
//! Modes:
//!   Hold      — press V to start, release to commit
//!   Locked    — double-tap V to enter, tap V again to commit + exit

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::key_code::KeyCode;
use crate::platform::{Platform, PttTrayState};

/// Delay before showing any placeholder — quick taps (<150ms) stay invisible.
/// A press of up to twice that is still a tap.
pub(super) const PLACEHOLDER_DELAY_MS: u64 = 150;

/// Path to the context file shared with the otoji subprocess.
/// Written on press (AX tree snapshot), read by otoji on PTT end.
pub fn ptt_context_file_path() -> String {
    format!("/tmp/capslockx-otoji-ctx-{}.txt", std::process::id())
}

/// Max interval between two taps to count as double-click (ms).
const DOUBLE_TAP_MS: u64 = 500;

/// otoji recognizes nothing in a recording of less than a second.
const SHORTEST: Duration = Duration::from_millis(1200);

/// otoji looks for new commands every 10 ms, and takes a start before an end that came first.
const APART: Duration = Duration::from_millis(100);

/// Result of `on_release`.
#[derive(Debug, PartialEq)]
pub enum PttRelease {
    /// Quick tap — caller should handle note-toggle.
    Tap,
    /// Hold released — PTT committed text.
    Hold,
    /// Double-tap detected or already in locked mode.
    Locked,
}

// ── PttSession ───────────────────────────────────────────────────────────────

/// Tail glyph typed right after the body text. Represents the "live"
/// micro-state: mic starting, listening silent, listening with voice, or
/// polish pending.
#[derive(Copy, Clone, Debug, PartialEq)]
enum Tail {
    None,
    MicStarting,  // "."  — otoji subprocess not yet ready
    ListenSilent, // "-"  — mic_ready, VAD silent
    ListenVoice,  // "~"  — VAD detected voice
    Polishing,    // "…"  — ptt_final received, awaiting upgrade
}

impl Tail {
    fn glyph(self) -> Option<&'static str> {
        match self {
            Tail::None => None,
            Tail::MicStarting => Some("."),
            Tail::ListenSilent => Some("-"),
            Tail::ListenVoice => Some("~"),
            Tail::Polishing => Some("…"),
        }
    }
}

/// What otoji does for push-to-talk.
#[derive(Default)]
struct Recording {
    /// Since when it records.
    since: Option<Instant>,
    /// When it was told to end, until it has answered.
    ended: Option<Instant>,
    /// It answers each end with a `ptt_final`, one after the other. These are still to come.
    answers: VecDeque<Answer>,
}

struct Answer {
    /// Nobody wants what was said around a tap.
    is_wanted: bool,
    /// If it is not there by then, it is lost.
    due: Instant,
}

impl Recording {
    fn end(&mut self, length: Duration, is_wanted: bool) {
        let now = Instant::now();
        let due = now + patience(length);
        self.answers.push_back(Answer { is_wanted, due });
        self.ended = Some(now);
    }

    /// An answer has come. Returns whether its text is wanted, and whether it was the last one.
    fn answer(&mut self, has_text: bool) -> (bool, bool) {
        self.forget_lost();
        // A tap is too short for a text. So this one belongs to what was said after the tap.
        let wanted = self.answers.iter().position(|answer| answer.is_wanted);
        if let (true, Some(wanted)) = (has_text, wanted) {
            self.answers.drain(..wanted);
        }
        let answer = self.answers.pop_front();
        let is_last = self.answers.is_empty();
        if is_last {
            self.ended = None;
        }
        (answer.is_none_or(|answer| answer.is_wanted), is_last)
    }

    /// otoji has recognized something, which took so long. So it still works on what it has
    /// heard, one thing after the other, and that can be minutes behind.
    fn goes_on(&mut self, took: Duration) {
        let due = Instant::now() + patience(took);
        for answer in &mut self.answers {
            answer.due = answer.due.max(due);
        }
    }

    fn forget_lost(&mut self) {
        let now = Instant::now();
        self.answers.retain(|answer| answer.due > now);
    }
}

/// How long to wait for a sign that otoji still works, if one recognition takes so long. Even a
/// busy computer needs hardly longer for it than the sound itself lasts.
fn patience(one: Duration) -> Duration {
    Duration::from_secs(10) + 3 * one
}

pub struct PttSession {
    platform: Arc<dyn Platform>,
    /// Body text currently typed at the cursor (partial or raw committed
    /// segment), **without** the tail glyph. The tail is tracked separately
    /// so VAD can swap `./−/~` without disturbing the body.
    displayed: Arc<Mutex<String>>,
    /// Active tail glyph. Reflects micro-state: mic starting, listening
    /// silent, listening with voice, polish pending, or none.
    tail: Arc<Mutex<Tail>>,
    /// Monotonic token — cancels stale deferred tasks.
    token_counter: AtomicU64,
    /// True when locked PTT mode is active (double-tap to enter).
    locked: AtomicBool,
    /// Note mode: the live subtitles are on, so the tray never says that nobody listens.
    pub(super) note_active: AtomicBool,
    /// Since when V is held, as long as its release has something to do.
    pressed_at: Mutex<Option<Instant>>,
    /// When V was pressed, the text of the press before was still on its way.
    waits: AtomicBool,
    /// Timestamp of last tap release — for double-click detection.
    last_tap_time: Mutex<Option<Instant>>,
    /// Text that was last typed by `on_ptt_final` — used by `on_ptt_upgrade`
    /// to compute a minimal diff against the polished version.
    last_committed: Mutex<String>,
    /// True once otoji's mic is ready (first status/partial received).
    mic_ready: Arc<AtomicBool>,
    /// Signals that a PTT session is active (between press and release/commit).
    ptt_active: AtomicBool,
    recording: Mutex<Recording>,
    /// VAD silence threshold for auto-commit (ms). 0 = disabled.
    vad_auto_release_ms: AtomicU64,
    /// Cancels stale VAD auto-release timers when VAD returns to active.
    vad_token: AtomicU64,
    /// Shared reference to OtojiBackend for getting pid.
    otoji: Arc<super::voice_otoji::OtojiBackend>,
    /// Placeholder delay (ms). Defaults to PLACEHOLDER_DELAY_MS; tests widen
    /// it so a slow runner can't race a quick tap past the threshold.
    placeholder_delay_ms: AtomicU64,
}

impl PttSession {
    pub fn new(
        platform: Arc<dyn Platform>,
        otoji: Arc<super::voice_otoji::OtojiBackend>,
    ) -> Arc<Self> {
        Arc::new(Self {
            platform,
            displayed: Arc::new(Mutex::new(String::new())),
            tail: Arc::new(Mutex::new(Tail::None)),
            token_counter: AtomicU64::new(0),
            locked: AtomicBool::new(false),
            note_active: AtomicBool::new(false),
            pressed_at: Mutex::new(None),
            waits: AtomicBool::new(false),
            last_tap_time: Mutex::new(None),
            last_committed: Mutex::new(String::new()),
            mic_ready: Arc::new(AtomicBool::new(false)),
            ptt_active: AtomicBool::new(false),
            recording: Mutex::default(),
            vad_auto_release_ms: AtomicU64::new(0),
            vad_token: AtomicU64::new(0),
            otoji,
            placeholder_delay_ms: AtomicU64::new(PLACEHOLDER_DELAY_MS),
        })
    }

    /// Test hook: override the placeholder delay (see field doc).
    #[cfg(test)]
    pub fn set_placeholder_delay_ms(&self, ms: u64) {
        self.placeholder_delay_ms.store(ms, Ordering::Relaxed);
    }

    /// Returns true while the user is holding V (PTT recording in progress).
    pub fn is_active(&self) -> bool {
        self.ptt_active.load(Ordering::Relaxed)
    }

    /// Whether a text may still come. After a long dictation that can take minutes.
    pub fn awaits_text(&self) -> bool {
        let mut recording = self.recording.lock().unwrap();
        recording.forget_lost();
        recording.since.is_some() || !recording.answers.is_empty()
    }

    /// What is shown at the cursor stays as it is, because the cursor is somewhere else by now.
    pub fn leave_text(&self) {
        let mut displayed = self.displayed.lock().unwrap();
        displayed.clear();
        *self.tail.lock().unwrap() = Tail::None;
    }

    /// Hot-reload VAD auto-release threshold. 0 = disabled.
    pub fn set_vad_auto_release_ms(&self, ms: u64) {
        self.vad_auto_release_ms.store(ms, Ordering::Relaxed);
    }

    /// Mark mic as ready (called when otoji sends first status/partial).
    pub fn set_mic_ready(&self) {
        self.mic_ready.store(true, Ordering::Relaxed);
    }

    /// Feed is no longer needed — otoji handles audio internally.
    /// Kept as a no-op for backward compatibility during transition.
    pub fn feed(&self, _samples_16k: &[f32]) {
        // Set mic_ready on first non-empty feed (otoji's cpal callback is running).
        if !self.mic_ready.swap(true, Ordering::Relaxed) {
            eprintln!("[CLX] PTT: mic ready (via feed)");
        }
    }

    /// Called when otoji emits `{"type":"open"}` — the control socket is now bound.
    /// If the user is already holding V (ptt_active), send PTT_START now.
    pub fn on_otoji_open(&self) {
        if self.ptt_active.load(Ordering::Relaxed) {
            eprintln!("[CLX] PTT: otoji open — retrying PTT_START");
            self.send_ptt_start();
        }
    }

    /// otoji does not run, or not any more. Nothing of what it was asked for will come, and
    /// the release of a key that is still held starts nothing.
    pub fn on_otoji_gone(&self) {
        *self.pressed_at.lock().unwrap() = None;
        self.mic_ready.store(false, Ordering::Relaxed);
        *self.recording.lock().unwrap() = Recording::default();
        self.locked.store(false, Ordering::Relaxed);
        self.token_counter.fetch_add(1, Ordering::Relaxed);
        if self.ptt_active.swap(false, Ordering::Relaxed) {
            self.set_tail(Tail::None);
            self.tray_at_rest();
        }
    }

    /// V key pressed. Returns `true` if consumed (lock-exit).
    pub fn on_press(self: &Arc<Self>) -> bool {
        if self.locked.load(Ordering::Relaxed) {
            eprintln!("[CLX] PTT: V pressed while locked → committing & unlocking");
            self.locked.store(false, Ordering::Relaxed);
            self.token_counter.fetch_add(1, Ordering::Relaxed);
            // Send SIGUSR2 to otoji → triggers ptt_final event.
            if !self.end_recording() {
                self.discard();
            }
            // Don't clear displayed here — ptt_final handler will do it.
            return true;
        }

        *self.pressed_at.lock().unwrap() = Some(Instant::now());
        // The text of the press before may still be on its way. It replaces what is shown.
        let waits = self.is_active();
        self.waits.store(waits, Ordering::Relaxed);
        if !waits {
            *self.displayed.lock().unwrap() = String::new();
        }
        self.platform.set_ptt_tray_state(PttTrayState::Recording);

        if super::voice_otoji::has_polisher() {
            fetch_context();
        }
        self.begin();
        false
    }

    /// Begin a segment, now or as soon as otoji is ready, and show at the cursor how far
    /// that is.
    fn begin(self: &Arc<Self>) {
        let token = self.token_counter.fetch_add(1, Ordering::Relaxed) + 1;
        self.ptt_active.store(true, Ordering::Relaxed);
        self.send_ptt_start();
        let this = Arc::clone(self);
        let begin = Instant::now();
        std::thread::Builder::new()
            .name("ptt-init".into())
            .spawn(move || {
                let is_current = || this.token_counter.load(Ordering::Relaxed) == token;
                let delay = this.placeholder_delay_ms.load(Ordering::Relaxed);
                std::thread::sleep(Duration::from_millis(delay));
                // "." — mic still starting. On a busy computer that can take long.
                if !this.mic_ready.load(Ordering::Relaxed) {
                    this.set_tail_if(is_current, Tail::MicStarting);
                }
                while is_current() && !this.mic_ready.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(50));
                }
                std::thread::sleep(APART.saturating_sub(begin.elapsed()));
                if !is_current() {
                    return;
                }
                this.send_ptt_start();
                // Haptic tap the instant the mic is ready, so the user knows
                // when to start talking (otherwise the first syllables get
                // clipped during the cold-start window). Cheap; fires once per
                // press since we're past the token guard.
                this.platform.haptic_feedback();
                // "-" — mic ready, awaiting VAD. Flips to "~" on on_vad(true).
                this.set_tail_if(is_current, Tail::ListenSilent);
            })
            .ok();
    }

    /// Whether locked PTT mode is active.
    pub fn is_locked(&self) -> bool {
        self.locked.load(Ordering::Relaxed)
    }

    /// V key released.
    pub fn on_release(self: &Arc<Self>) -> PttRelease {
        if self.locked.load(Ordering::Relaxed) {
            return PttRelease::Locked;
        }
        let Some(pressed_at) = self.pressed_at.lock().unwrap().take() else {
            return PttRelease::Hold; // It has ended the locked mode, or otoji has ended.
        };

        self.token_counter.fetch_add(1, Ordering::Relaxed);

        let limit = Duration::from_millis(2 * self.placeholder_delay_ms.load(Ordering::Relaxed));
        let waits = self.waits.load(Ordering::Relaxed);
        let has_text = !waits && !self.displayed.lock().unwrap().is_empty();
        if !has_text && pressed_at.elapsed() < limit {
            // Quick tap — check for double-click.
            self.drop_recording(pressed_at);
            let mut last = self.last_tap_time.lock().unwrap();
            let is_double = last
                .map(|t| t.elapsed().as_millis() < DOUBLE_TAP_MS as u128)
                .unwrap_or(false);
            if is_double {
                *last = None;
                eprintln!("[CLX] PTT: double-tap → entering locked mode");
                self.locked.store(true, Ordering::Relaxed);
                self.begin();
                return PttRelease::Locked;
            }
            *last = Some(Instant::now());
            return PttRelease::Tap;
        }

        *self.last_tap_time.lock().unwrap() = None;
        // Send SIGUSR2 → otoji will emit ptt_final, also when nothing was said.
        // Else don't clear displayed yet — on_ptt_final will handle it.
        if !self.end_recording() {
            self.discard();
        }
        PttRelease::Hold
    }

    /// V was a letter in a text, so nothing comes of the press.
    pub fn cancel(self: &Arc<Self>) {
        let pressed_at = self.pressed_at.lock().unwrap().take();
        if let Some(pressed_at) = pressed_at {
            self.token_counter.fetch_add(1, Ordering::Relaxed);
            self.drop_recording(pressed_at);
        }
    }

    /// Nobody wants what was said during this press.
    fn drop_recording(self: &Arc<Self>, pressed_at: Instant) {
        let since = self.recording.lock().unwrap().since;
        if since.is_some_and(|begin| begin < pressed_at) {
            self.end_recording(); // It began with the press before, and that text is wanted.
            return;
        }
        self.send_ptt_end(false);
        if !self.waits.load(Ordering::Relaxed) {
            self.discard();
        }
    }

    /// Push-to-talk is over.
    fn tray_at_rest(&self) {
        let has_note = self.note_active.load(Ordering::Relaxed);
        self.platform.set_ptt_tray_state(match has_note {
            true => PttTrayState::NoteMode,
            false => PttTrayState::Idle,
        });
    }

    /// There will be no text. Erase what is shown at the cursor.
    fn discard(&self) {
        self.ptt_active.store(false, Ordering::Relaxed);
        self.set_body(String::new(), Tail::None);
        self.tray_at_rest();
    }

    // ── otoji event handlers (called from otoji reader thread) ───────────

    /// Called when otoji emits a `decode` event: it has recognized something in `took`.
    pub fn on_decode(&self, took: Duration) {
        self.recording.lock().unwrap().goes_on(took);
    }

    /// Called when otoji emits a `ptt_partial` event.
    pub fn on_ptt_partial(&self, text: &str) {
        if !self.ptt_active.load(Ordering::Relaxed) {
            return;
        }
        if text.is_empty() {
            return;
        }
        // Body = partial text; tail = VoiceDetected (partial implies voice).
        self.set_body(text.to_string(), Tail::ListenVoice);
    }

    /// Called when otoji emits a `vad` event. Drives tail glyph and optionally
    /// auto-commits the PTT segment after a configured silence duration.
    pub fn on_vad(self: &Arc<Self>, active: bool) {
        if !self.ptt_active.load(Ordering::Relaxed) {
            return;
        }
        // Mirror VAD on/off to the otoji-tray icon.
        super::voice_otoji::notify_tray(if active {
            super::voice_otoji::TrayState::ListenVoice
        } else {
            super::voice_otoji::TrayState::ListenSilent
        });

        if active {
            // Voice resumed — cancel any pending auto-release timer.
            self.vad_token.fetch_add(1, Ordering::Relaxed);
        } else {
            // Silence — start auto-release countdown if configured and body non-empty.
            let ms = self.vad_auto_release_ms.load(Ordering::Relaxed);
            if ms > 0 && !self.displayed.lock().unwrap().is_empty() {
                let token = self.vad_token.fetch_add(1, Ordering::Relaxed) + 1;
                let this = Arc::clone(self);
                std::thread::Builder::new()
                    .name("vad-auto-release".into())
                    .spawn(move || {
                        std::thread::sleep(Duration::from_millis(ms));
                        if this.vad_token.load(Ordering::Relaxed) != token {
                            return;
                        }
                        if !this.ptt_active.load(Ordering::Relaxed) {
                            return;
                        }
                        eprintln!("[CLX] PTT: VAD auto-release after {}ms silence", ms);
                        this.ptt_active.store(false, Ordering::Relaxed);
                        this.send_ptt_end(true);
                    })
                    .ok();
            }
        }

        // Tail glyph: only flip while body is still empty (pre-partial state).
        let body_empty = self.displayed.lock().unwrap().is_empty();
        if !body_empty {
            return;
        }
        let current = *self.tail.lock().unwrap();
        let can_flip = matches!(current, Tail::ListenSilent | Tail::ListenVoice);
        if !can_flip {
            return;
        }
        self.set_tail(if active {
            Tail::ListenVoice
        } else {
            Tail::ListenSilent
        });
    }

    /// Called when otoji emits a `ptt_final` event — the RAW transcription,
    /// typed immediately while polish runs in the background.
    pub fn on_ptt_final(self: &Arc<Self>, text: &str) {
        let text = text.trim();
        let (is_wanted, is_last) = self.recording.lock().unwrap().answer(!text.is_empty());
        let text = if is_wanted { text } else { "" };
        if is_wanted {
            // What is right of the live span stays. It is one no longer: from now on only
            // on_ptt_upgrade changes it, which knows it as last_committed.
            let mut displayed = self.displayed.lock().unwrap();
            self.replace(&mut displayed, text.to_string(), Tail::None);
            displayed.clear();
        }
        if !text.is_empty() {
            eprintln!("[CLX] PTT: final (raw) -> {:?}", text);
            *self.last_committed.lock().unwrap() = text.to_string();
        }
        if !text.is_empty() && self.otoji.improves.load(Ordering::Relaxed) {
            // The "…" tail IS tracked via `tail` so on_vad/set_body know
            // to leave it alone (Polishing is not in the flippable set).
            self.set_tail(Tail::Polishing);
            self.platform.set_ptt_tray_state(PttTrayState::Processing);

            let this = Arc::clone(self);
            std::thread::Builder::new()
                .name("ptt-tray-reset".into())
                .spawn(move || {
                    std::thread::sleep(Duration::from_secs(3));
                    // Drop the "…" tail if upgrade never arrived. Body is
                    // already empty so set_body just clears the tail glyph.
                    if *this.tail.lock().unwrap() == Tail::Polishing {
                        this.set_body(String::new(), Tail::None);
                    }
                    this.tray_at_rest();
                })
                .ok();
        }

        // (on_ptt_upgrade may arrive later with polished text — we diff-update there.)

        if !is_last {
            return; // The rest is about the recording after it.
        }
        // If locked mode, start a new PTT segment for the next utterance.
        if self.locked.load(Ordering::Relaxed) {
            self.ptt_active.store(true, Ordering::Relaxed);
            self.send_ptt_start();
        } else if self.pressed_at.lock().unwrap().is_some() {
            // V is held again already, and this was the text of the press before.
            self.waits.store(false, Ordering::Relaxed);
        } else if *self.tail.lock().unwrap() == Tail::Polishing {
            self.ptt_active.store(false, Ordering::Relaxed);
        } else {
            self.discard();
        }
    }

    /// Called when otoji emits a `ptt_translated` event. Behavior depends on
    /// the translation config (env-driven in Phase 1):
    ///
    /// - `CLX_TRANSLATE_TYPE=original` (default): ignore — typed text stays
    ///   in the source language.
    /// - `CLX_TRANSLATE_TYPE=translated`: replace the already-typed original
    ///   with the translation.
    /// - `CLX_TRANSLATE_TYPE=both`: append the translation after the original,
    ///   joined by `CLX_TRANSLATE_BOTH_TEMPLATE` (default `\n`) — or rendered
    ///   via the template if it contains `__ORIGINAL__` / `__TRANSLATION__`.
    pub fn on_ptt_translated(&self, translated: &str, _lang: &str) {
        let translated = translated.trim();
        if translated.is_empty() {
            return;
        }
        // Drop polish tail if still showing.
        if *self.tail.lock().unwrap() == Tail::Polishing {
            self.set_body(String::new(), Tail::None);
        }

        let mode = std::env::var("CLX_TRANSLATE_TYPE").unwrap_or_else(|_| "original".into());
        match mode.as_str() {
            "translated" => {
                // Replace original with translation (like ptt_upgrade).
                let mut prev = self.last_committed.lock().unwrap();
                if translated == *prev {
                    return;
                }
                let prev_chars = prev.chars().count();
                let new_chars = translated.chars().count();
                if (prev_chars as isize - new_chars as isize).abs() > 200 {
                    eprintln!("[CLX] PTT: translation skipped — size delta too large");
                    return;
                }
                let common: usize = prev
                    .chars()
                    .zip(translated.chars())
                    .take_while(|(a, b)| a == b)
                    .count();
                let old_tail = prev_chars - common;
                let new_tail: String = translated.chars().skip(common).collect();
                for _ in 0..old_tail {
                    self.platform.key_tap(KeyCode::Backspace);
                }
                if !new_tail.is_empty() {
                    self.platform.type_text(&new_tail);
                }
                *prev = translated.to_string();
                eprintln!("[CLX] PTT: translated → {:?}", translated);
            }
            "both" => {
                // Append translation after original, using template.
                let tmpl = std::env::var("CLX_TRANSLATE_BOTH_TEMPLATE")
                    .unwrap_or_else(|_| "__ORIGINAL__\n__TRANSLATION__".into());
                let orig = self.last_committed.lock().unwrap().clone();
                let rendered = tmpl
                    .replace("__ORIGINAL__", &orig)
                    .replace("__TRANSLATION__", translated)
                    .replace("\\n", "\n");
                // Diff against what's already displayed (= orig).
                let common: usize = orig
                    .chars()
                    .zip(rendered.chars())
                    .take_while(|(a, b)| a == b)
                    .count();
                let old_tail = orig.chars().count() - common;
                let new_tail: String = rendered.chars().skip(common).collect();
                for _ in 0..old_tail {
                    self.platform.key_tap(KeyCode::Backspace);
                }
                if !new_tail.is_empty() {
                    self.platform.type_text(&new_tail);
                }
                *self.last_committed.lock().unwrap() = rendered;
                eprintln!("[CLX] PTT: both (orig + translation) appended");
            }
            _ => {
                // "original" or unknown — do nothing.
            }
        }
    }

    /// Called when otoji emits a `ptt_upgrade` event — the polished version
    /// of the most recent `ptt_final`. Diff-updates the cursor: backspace the
    /// differing suffix, type the new suffix. Usually just a character or two.
    pub fn on_ptt_upgrade(&self, polished: &str) {
        let polished = polished.trim();
        // Drop the "…" polish tail before diff-replacing the raw text.
        // `displayed` body is empty (raw was typed direct, not tracked) so
        // set_body just deletes the tail glyph.
        if *self.tail.lock().unwrap() == Tail::Polishing {
            self.set_body(String::new(), Tail::None);
        }
        let mut prev = self.last_committed.lock().unwrap();
        if polished == *prev || polished.is_empty() {
            return;
        }
        // Safety net: if polish changed the text drastically, skip the upgrade
        // to avoid a jarring rewrite. Conservative threshold.
        let prev_chars = prev.chars().count();
        let new_chars = polished.chars().count();
        let size_delta = (prev_chars as isize - new_chars as isize).abs();
        if size_delta > 20 {
            eprintln!(
                "[CLX] PTT: upgrade skipped — size delta too large ({prev_chars} → {new_chars})"
            );
            return;
        }

        // Find longest common prefix.
        let common: usize = prev
            .chars()
            .zip(polished.chars())
            .take_while(|(a, b)| a == b)
            .count();
        let old_tail_chars = prev_chars - common;
        let new_tail: String = polished.chars().skip(common).collect();

        eprintln!(
            "[CLX] PTT: upgrade {:?} → {:?} (bs={}, type={:?})",
            &**prev, polished, old_tail_chars, new_tail
        );

        for _ in 0..old_tail_chars {
            self.platform.key_tap(KeyCode::Backspace);
        }
        if !new_tail.is_empty() {
            self.platform.type_text(&new_tail);
        }
        *prev = polished.to_string();
        self.tray_at_rest();
    }

    // ── Internal ─────────────────────────────────────────────────────────

    /// Send PTT_START to otoji via control socket (all platforms), unless it records already
    /// or nobody speaks to it any more.
    fn send_ptt_start(&self) {
        let mut recording = self.recording.lock().unwrap();
        if self.pressed_at.lock().unwrap().is_none() && !self.is_locked() {
            return;
        }
        if recording.since.is_some() {
            return;
        }
        let is_too_soon = recording.ended.is_some_and(|at| at.elapsed() < APART);
        // Until it is ready, otoji takes commands and forgets them.
        let can_start = self.mic_ready.load(Ordering::Relaxed) && !is_too_soon;
        if can_start && self.otoji.send_control("PTT_START") {
            recording.since = Some(Instant::now());
            eprintln!("[CLX] PTT: sent PTT_START via control socket");
        } else {
            eprintln!("[CLX] PTT: otoji is not ready for PTT_START (will retry)");
        }
    }

    /// End the recording, but not before otoji can recognize something in it. Returns whether
    /// otoji will answer with a `ptt_final`.
    fn end_recording(self: &Arc<Self>) -> bool {
        let since = self.recording.lock().unwrap().since;
        let rest = since.map_or(Duration::ZERO, |begin| {
            SHORTEST.saturating_sub(begin.elapsed())
        });
        if rest.is_zero() {
            return self.send_ptt_end(true);
        }
        {
            // Else the text would erase a key that is typed until then, and not the mark.
            let mut displayed = self.displayed.lock().unwrap();
            if displayed.is_empty() {
                self.replace(&mut displayed, String::new(), Tail::None);
            }
        }
        let this = Arc::clone(self);
        let token = self.token_counter.load(Ordering::Relaxed);
        let wait = move || {
            std::thread::sleep(rest);
            // Else V is held again, and the recording goes on with it.
            let is_over = this.token_counter.load(Ordering::Relaxed) == token;
            if is_over && !this.send_ptt_end(true) {
                this.discard();
            }
        };
        let thread = std::thread::Builder::new().name("ptt-end".into());
        thread.spawn(wait).is_ok()
    }

    /// The same at once.
    fn send_ptt_end(&self, is_wanted: bool) -> bool {
        let mut recording = self.recording.lock().unwrap();
        let Some(begin) = recording.since.take() else {
            return !recording.answers.is_empty();
        };
        let is_sent = self.otoji.send_control("PTT_END");
        eprintln!("[CLX] PTT: PTT_END via control socket, sent: {is_sent}");
        if is_sent {
            recording.end(begin.elapsed(), is_wanted);
        }
        is_sent
    }

    /// Atomically replace the live (body + tail) span at the cursor using a
    /// common-prefix diff. Anything to the left of the live span (committed
    /// segments, text0) is never touched.
    fn set_body(&self, new_body: String, new_tail: Tail) {
        self.replace(&mut self.displayed.lock().unwrap(), new_body, new_tail);
    }

    fn replace(&self, displayed: &mut String, new_body: String, new_tail: Tail) {
        let mut tail = self.tail.lock().unwrap();
        let old: String = format!("{}{}", &**displayed, tail.glyph().unwrap_or(""));
        let new: String = format!("{}{}", new_body, new_tail.glyph().unwrap_or(""));

        let common: usize = old
            .chars()
            .zip(new.chars())
            .take_while(|(a, b)| a == b)
            .count();
        let old_tail_chars = old.chars().count() - common;
        let new_tail_str: String = new.chars().skip(common).collect();

        for _ in 0..old_tail_chars {
            self.platform.key_tap(KeyCode::Backspace);
        }
        if !new_tail_str.is_empty() {
            self.platform.type_text(&new_tail_str);
        }
        *displayed = new_body;
        *tail = new_tail;
    }

    /// Update only the tail glyph, leaving the body alone.
    fn set_tail(&self, new_tail: Tail) {
        self.set_tail_if(|| true, new_tail);
    }

    /// The same if `is_current`, which no erasing can overtake.
    fn set_tail_if(&self, is_current: impl Fn() -> bool, new_tail: Tail) {
        let mut displayed = self.displayed.lock().unwrap();
        if is_current() {
            let body = displayed.clone();
            self.replace(&mut displayed, body, new_tail);
        }
    }
}

/// Write down what is on the screen for the language model that improves the text.
///
/// Fetch AX tree + Vision OCR in parallel — both complete during
/// the user's speech and become available to otoji (via ctx file)
/// by the time the user releases V. Zero added latency on the
/// critical path. OCR is the one that rescues STT drops of short
/// technical tokens (CLI, tmux, PR numbers) that AX doesn't expose
/// but the on-screen pixels do.
fn fetch_context() {
    std::thread::Builder::new()
        .name("ptt-ctx-fetch".into())
        .spawn(|| {
            let ax_handle = std::thread::Builder::new()
                .name("ptt-ax-fetch".into())
                .spawn(fetch_frontmost_ax_tree)
                .ok();
            let ocr_handle = std::thread::Builder::new()
                .name("ptt-ocr-fetch".into())
                .spawn(fetch_frontmost_ocr)
                .ok();
            let tree = ax_handle.and_then(|h| h.join().ok()).unwrap_or_default();
            let ocr = ocr_handle.and_then(|h| h.join().ok()).unwrap_or_default();
            let mut ctx = tree;
            if !ocr.trim().is_empty() {
                if !ctx.is_empty() && !ctx.ends_with('\n') {
                    ctx.push('\n');
                }
                ctx.push_str("[OCR]\n");
                ctx.push_str(&ocr);
            }
            let path = ptt_context_file_path();
            let tmp = format!("{path}.tmp");
            if std::fs::write(&tmp, &ctx).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        })
        .ok();
}

/// Fetch the frontmost app's accessibility tree via osascript (System Events).
/// Never calls AX APIs directly — that hangs in kernel without Accessibility
/// permission. Safe on macOS, empty string on other platforms.
#[cfg(target_os = "macos")]
fn fetch_frontmost_ax_tree() -> String {
    let script = r#"
tell application "System Events"
    set fp to first application process whose frontmost is true
    set appName to name of fp
    set res to "[AX] app=" & appName & linefeed
    try
        repeat with w in (windows of fp)
            try
                set wName to name of w
                set res to res & "  window \"" & wName & "\"" & linefeed
            end try
            try
                repeat with e in (UI elements of w)
                    try
                        set eRole to role of e
                        set eTitle to ""
                        try
                            set eTitle to title of e
                        end try
                        if eTitle is "" then try
                            set eTitle to description of e
                        end try
                        if eTitle is "" then try
                            set eTitle to value of e as string
                        end try
                        set res to res & "    " & eRole & " \"" & eTitle & "\"" & linefeed
                    end try
                end repeat
            end try
        end repeat
    end try
    return res
end tell
"#;
    match std::process::Command::new("osascript")
        .arg("-e")
        .arg(script)
        .output()
    {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).into_owned(),
        _ => String::new(),
    }
}

#[cfg(not(target_os = "macos"))]
fn fetch_frontmost_ax_tree() -> String {
    String::new()
}

/// Capture the frontmost window and run Vision OCR on it. Invokes the
/// sibling `clx-ocr` binary (Swift, compiled by build.sh). Returns the
/// empty string if the binary is missing, permission is denied, or the
/// 3s budget expires.
#[cfg(target_os = "macos")]
fn fetch_frontmost_ocr() -> String {
    // Look for clx-ocr next to the current executable.
    let Ok(exe) = std::env::current_exe() else {
        return String::new();
    };
    let Some(dir) = exe.parent() else {
        return String::new();
    };
    let ocr_bin = dir.join("clx-ocr");
    if !ocr_bin.exists() {
        return String::new();
    }

    match std::process::Command::new(&ocr_bin).output() {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).into_owned(),
        _ => String::new(),
    }
}

#[cfg(not(target_os = "macos"))]
fn fetch_frontmost_ocr() -> String {
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_answer_does_not_take_the_place_of_a_later_one() {
        let second = Duration::from_secs(1);
        let mut recording = Recording::default();
        recording.end(second * 5, true);
        recording.end(second / 5, false);
        recording.end(second * 5, true);
        assert_eq!(recording.answer(true), (true, false));
        // The one to the tap is lost: a tap has no text.
        assert_eq!(recording.answer(true), (true, true));

        recording.end(second * 5, true);
        recording.answers[0].due = Instant::now();
        recording.end(second / 5, false);
        assert_eq!(recording.answer(false), (false, true));
        // Whatever comes without being asked for is typed.
        assert_eq!(recording.answer(true), (true, true));
    }

    #[test]
    fn an_answer_is_awaited_as_long_as_otoji_works() {
        let second = Duration::from_secs(1);
        let mut recording = Recording::default();
        recording.end(second * 60, true);
        recording.end(second * 5, true);
        // In tens of seconds, because the computer can be slow.
        let left = |recording: &Recording| {
            let left = |answer: &Answer| (answer.due - Instant::now()).as_secs() / 10 + 1;
            recording.answers.iter().map(left).collect::<Vec<_>>()
        };
        assert_eq!(left(&recording), [19, 3]);
        recording.goes_on(second * 20);
        assert_eq!(left(&recording), [19, 7]);
        recording.goes_on(second * 90);
        assert_eq!(left(&recording), [28, 28]);
    }
}
