//! V: speak instead of typing.
//!
//! - Hold V: what you say is typed at the cursor (push-to-talk, see `voice_ptt`).
//! - Tap V: live subtitles in the overlay, until the next tap ("note mode").
//! - Tap V twice: as if you held it, until the next tap.
//!
//! otoji opens the microphone and recognizes the speech, as a program of its own (see
//! `voice_otoji`). clx loads no speech model, so voice costs nothing until it is used. When
//! otoji is missing, `voice_setup` offers to install it.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::voice_otoji::{self, News, OtojiBackend, TrayState};
use super::voice_ptt::{PttRelease, PttSession, PLACEHOLDER_DELAY_MS};
use super::voice_setup::{self, State, VoiceSetup, OFFER};
use super::wake_word::{WakeWordConfig, WakeWordListener};
use crate::key_code::KeyCode;
use crate::platform::{Platform, PttTrayState};
use crate::state::ClxConfig;

/// How long otoji runs on after its last use, so that the next press does not have to wait
/// for the model. The microphone stays open for that time, but otoji ignores what it hears.
const IDLE: Duration = Duration::from_secs(30);
/// Only not at once after the live subtitles: it completes a sentence after 3 s of silence.
const LAST_SENTENCE: Duration = Duration::from_secs(4);

/// What is held shorter is a tap.
const TAP: Duration = Duration::from_millis(2 * PLACEHOLDER_DELAY_MS);
/// The Space between two words is shorter. The engine has the same limit.
const SPACE: Duration = Duration::from_millis(200);

const SILENCE: &str = "The microphone gives no sound. Allow CapsLockX to use it under\n\
                       System Settings → Privacy & Security → Microphone,\n\
                       then press Space+V again.";

/// One press of V. It can also be a letter: in a fast " v", V is down before Space is up. Then
/// Space goes up first, soon after V went down, and V soon after it.
struct Press {
    since: Instant,
    /// otoji is not ready, so this is about its installation.
    for_setup: bool,
    /// It is no command if it is short.
    is_doubtful: AtomicBool,
    /// Known when V is up.
    is_letter: OnceLock<bool>,
}

impl Press {
    fn new(for_setup: bool) -> Arc<Self> {
        Arc::new(Self {
            since: Instant::now(),
            for_setup,
            is_doubtful: AtomicBool::new(false),
            is_letter: OnceLock::new(),
        })
    }

    /// V is up. Returns whether it was a letter.
    fn end(&self) -> bool {
        *self
            .is_letter
            .get_or_init(|| self.is_doubtful.load(Ordering::Relaxed) && self.since.elapsed() < TAP)
    }

    /// Wait until it is clear whether this is a command or a letter.
    fn is_command(&self) -> bool {
        loop {
            if let Some(is_letter) = self.is_letter.get() {
                return !is_letter;
            }
            let is_doubtful = self.is_doubtful.load(Ordering::Relaxed);
            if self.since.elapsed() >= if is_doubtful { TAP } else { TAP / 2 } {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

pub struct VoiceModule {
    platform: Arc<dyn Platform>,
    setup: Arc<VoiceSetup>,
    /// The press of V that is not over.
    press: Mutex<Option<Arc<Press>>>,
    /// When Space went down.
    space: Mutex<Option<Instant>>,
    otoji: Arc<OtojiBackend>,
    /// Push-to-talk: hold V to record, release to transcribe + type.
    ptt: Arc<PttSession>,
    /// Whether the live subtitles were on before they were switched last.
    note_before: AtomicBool,
    /// Echo cancellation.
    aec: AtomicBool,
    /// Always-on KWS listener — held here so its `Drop` runs on shutdown
    /// and reaps the otoji kws subprocess instead of leaving a zombie.
    wake_word_listener: Mutex<Option<WakeWordListener>>,
    /// Counts the uses of otoji, so that whoever is about to stop it knows of a later one.
    uses: AtomicU64,
    idle: Duration,
}

impl VoiceModule {
    pub fn new(platform: Arc<dyn Platform>, cfg: &ClxConfig) -> Arc<Self> {
        Self::with(platform, cfg, VoiceSetup::shared(), IDLE)
    }

    fn with(
        platform: Arc<dyn Platform>,
        cfg: &ClxConfig,
        setup: Arc<VoiceSetup>,
        idle: Duration,
    ) -> Arc<Self> {
        let otoji = Arc::new(OtojiBackend::new());
        let ptt = PttSession::new(Arc::clone(&platform), Arc::clone(&otoji));
        let voice = Self {
            platform,
            setup,
            press: Mutex::new(None),
            space: Mutex::new(None),
            otoji,
            ptt,
            note_before: AtomicBool::new(false),
            aec: AtomicBool::new(true),
            wake_word_listener: Mutex::new(None),
            uses: AtomicU64::new(0),
            idle,
        };
        voice.update_config(cfg);
        Arc::new(voice)
    }

    /// Start the wake-word listener with the given config. Idempotent:
    /// a second call replaces (and stops) the previous listener so we never
    /// stack KWS subprocesses. Normally called once from `Modules::new`
    /// after the ClxConfig is loaded.
    pub fn start_wake_word(&self, cfg: WakeWordConfig) {
        let new = WakeWordListener::try_start(Arc::clone(&self.ptt), cfg);
        // Replacing drops the old listener; its Drop kills the otoji kws child.
        *self.wake_word_listener.lock().unwrap() = new;
    }

    /// Take over changed preferences. Echo cancellation changes with the next start of otoji.
    pub fn update_config(&self, cfg: &ClxConfig) {
        self.ptt
            .set_vad_auto_release_ms(cfg.ptt_vad_auto_release_ms);
        let aec = matches!(cfg.aec_mode.as_str(), "always" | "dual-only");
        self.aec.store(aec, Ordering::Relaxed);
    }

    /// Look for otoji, so that the first press already knows whether it is there.
    pub fn preload(self: &Arc<Self>) {
        let this = Arc::clone(self);
        spawn("otoji-look", move || {
            voice_setup::clean_up();
            let Ok(program) = this.setup.look() else {
                eprintln!("[CLX] voice: otoji is missing or too old, V offers to install it");
                return;
            };
            eprintln!("[CLX] voice: otoji is {}", program.display());
            // Whoever wants the first press to be instant has it running from the start, in
            // standby: it transcribes nothing until V is pressed.
            if voice_otoji::prewarm_enabled() {
                this.start_otoji(&program);
            }
        });
    }

    pub fn is_mapped_key(&self, key: KeyCode) -> bool {
        key == KeyCode::V
    }

    /// IMPORTANT: This runs inside the CGEventTap callback — must NOT block
    /// for >200ms or macOS disables the event tap and CLX dies. All subprocess
    /// spawns (otoji, pgrep) happen on a background thread.
    pub fn on_key_down(self: &Arc<Self>, key: KeyCode) -> bool {
        if key != KeyCode::V {
            return false;
        }
        let state = self.setup.state();
        let press = Press::new(!matches!(state, State::Ready(_)));
        *self.press.lock().unwrap() = Some(Arc::clone(&press));
        let this = Arc::clone(self);
        let State::Ready(program) = state else {
            spawn("voice-setup", move || {
                if press.is_command() {
                    this.setup.on_press(&this.platform);
                }
            });
            return true;
        };
        eprintln!("[CLX] voice: V key pressed, activating...");
        self.uses.fetch_add(1, Ordering::Relaxed);
        let is_running = self.otoji.is_running();
        if !is_running {
            self.forget_otoji();
        }
        // Push-to-talk starts at once: whether this is a tap or a hold shows only later.
        // A press that ends the locked mode does nothing else.
        if self.ptt.on_press() {
            return true;
        }
        spawn("otoji-launch", move || {
            // Else the microphone would open for every fast " v" in a text.
            if !press.is_command() {
                return;
            }
            this.setup.leave_overlay();
            voice_otoji::notify_tray(TrayState::Starting);
            // The tray comes with voice and leaves with it. On a thread of its own, because
            // the microphone should not wait for it.
            let otoji = program.clone();
            spawn("otoji-tray-launch", move || {
                voice_otoji::ensure_tray_running(&otoji)
            });
            if !is_running {
                eprintln!("[CLX] voice: launching otoji backend (bg thread)");
                this.platform.show_voice_overlay();
                this.platform.update_voice_subtitle("otoji starting...");
                this.start_otoji(&program);
            }
        });
        true
    }

    /// Space went down, or up again. Not for a shortcut such as Cmd+Space.
    pub fn on_space(&self, pressed: bool) {
        let down = std::mem::replace(&mut *self.space.lock().unwrap(), pressed.then(Instant::now));
        let is_short = down.is_some_and(|down| down.elapsed() < SPACE);
        if let (false, true, Some(press)) = (pressed, is_short, &*self.press.lock().unwrap()) {
            let is_soon = press.since.elapsed() < TAP / 2;
            press.is_doubtful.store(is_soon, Ordering::Relaxed);
        }
    }

    /// The release of V will not be seen. The press ends here, and it was no tap: that would
    /// start the subtitles.
    pub fn let_go(self: &Arc<Self>) {
        if let Some(press) = &*self.press.lock().unwrap() {
            press.is_doubtful.store(true, Ordering::Relaxed);
        }
        self.on_key_up(KeyCode::V);
    }

    pub fn on_key_up(self: &Arc<Self>, key: KeyCode) -> bool {
        if key != KeyCode::V {
            return false;
        }
        let Some(press) = self.press.lock().unwrap().take() else {
            return true;
        };
        let is_letter = press.end();
        if press.for_setup {
            return true;
        }
        if is_letter {
            self.ptt.cancel(); // Its release changes nothing any more.
        }
        match self.ptt.on_release() {
            PttRelease::Hold => {
                eprintln!("[CLX] voice: hold release → waiting for otoji ptt_final");
                // Only hide the overlay if neither note mode nor a message keeps it visible.
                if !self.is_note_active() && !self.setup.is_shown() {
                    self.platform.hide_voice_overlay();
                }
            }
            PttRelease::Locked => {
                eprintln!("[CLX] voice: double-tap → PTT locked mode");
                // The first of the two taps was not meant for the subtitles.
                if self.is_note_active() != self.note_before.load(Ordering::Relaxed) {
                    self.toggle_note();
                }
                self.platform.set_ptt_tray_state(PttTrayState::Recording);
            }
            PttRelease::Tap => self.toggle_note(),
        }
        // Else it listens on without a key that is held.
        if !self.is_note_active() && !self.ptt.is_locked() {
            self.rest();
        }
        true
    }

    fn is_note_active(&self) -> bool {
        self.ptt.note_active.load(Ordering::Relaxed)
    }

    /// Start or stop the live subtitles.
    fn toggle_note(&self) {
        let on = !self.ptt.note_active.fetch_xor(true, Ordering::Relaxed);
        self.note_before.store(!on, Ordering::Relaxed);
        let what = if on { "started" } else { "stopped" };
        eprintln!("[CLX] voice: click → note {what}");
        if on {
            self.otoji.send_control("RESUME"); // Until `rest` sends it back into standby.
            self.platform.show_voice_overlay();
            self.platform.set_ptt_tray_state(PttTrayState::NoteMode);
        } else {
            self.platform.hide_voice_overlay();
            self.platform.set_ptt_tray_state(PttTrayState::Idle);
        }
    }

    /// Start otoji unless it runs. Not for the thread that handles the keys.
    fn start_otoji(self: &Arc<Self>, program: &Path) {
        let (platform, ptt) = (Arc::clone(&self.platform), Arc::clone(&self.ptt));
        let aec = self.aec.load(Ordering::Relaxed);
        let this = Arc::clone(self);
        let tell = move |news| {
            // A message stays for some time, and otoji should not have to wait for that.
            let this = Arc::clone(&this);
            spawn("otoji-news", move || this.on_news(news));
        };
        if let Err(why) = self.otoji.start(program, platform, Some(ptt), aec, tell) {
            self.on_news(News::Ended {
                was_ready: false,
                why,
            });
        }
    }

    fn on_news(self: &Arc<Self>, news: News) {
        match news {
            News::Ready => {
                // It starts in standby.
                if self.is_note_active() {
                    self.otoji.send_control("RESUME");
                }
            }
            News::Silence => {
                eprintln!("[CLX] voice: the microphone gives only zeros");
                let was_last = self.setup.say(&self.platform, SILENCE, OFFER);
                if was_last && self.is_note_active() {
                    self.toggle_note(); // There is nothing to show.
                    self.rest();
                }
            }
            News::Speech => {
                self.setup.leave_overlay();
                if !self.is_note_active() {
                    self.platform.hide_voice_overlay();
                }
            }
            News::Ended { was_ready, why } => {
                eprintln!("[CLX] voice: otoji has ended (ready: {was_ready}): {why}");
                if self.otoji.is_running() {
                    return; // The next one runs already.
                }
                self.forget_otoji();
                self.platform.set_ptt_tray_state(PttTrayState::Idle);
                self.rest(); // Its tray is left.
                if was_ready && why.is_empty() {
                    // Somebody has closed the overlay, and with it otoji.
                    self.platform.hide_voice_overlay();
                    return;
                }
                // Perhaps it was removed, or its model.
                let _ = self.setup.look();
                let what = if was_ready {
                    "otoji has stopped."
                } else {
                    "otoji did not start."
                };
                let text = format!("{what}\n{why}\nPress Space+V to try again.");
                let text = text.replace("\n\n", "\n");
                self.setup.say(&self.platform, &text, OFFER);
            }
        }
    }

    /// otoji does not run any more, so nothing that needs it goes on.
    fn forget_otoji(&self) {
        self.ptt.note_active.store(false, Ordering::Relaxed);
        self.ptt.on_otoji_gone();
    }

    /// Nobody speaks to otoji any more. It stays for the next press, which then does not have to
    /// wait for the model, but in standby. After a while it ends, which closes the microphone,
    /// and also its tray, but not before the last text has come: it would be lost.
    fn rest(self: &Arc<Self>) {
        let last_use = self.uses.fetch_add(1, Ordering::Relaxed) + 1;
        let this = Arc::clone(self);
        spawn("otoji-rest", move || {
            let is_idle = || this.uses.load(Ordering::Relaxed) == last_use;
            let stays_idle = |time: Duration| {
                let begin = Instant::now();
                while is_idle() && begin.elapsed() < time {
                    std::thread::sleep(time.min(Duration::from_millis(250)));
                }
                is_idle()
            };
            if !stays_idle(LAST_SENTENCE.min(this.idle)) {
                return;
            }
            this.otoji.send_control("STANDBY");
            if this.is_note_active() {
                this.otoji.send_control("RESUME"); // They were switched on just now.
            }
            while is_idle() && this.ptt.awaits_text() {
                std::thread::sleep(Duration::from_millis(250));
            }
            // Whoever wants every press to be instant keeps it for good.
            if voice_otoji::prewarm_enabled()
                || !stays_idle(this.idle.saturating_sub(LAST_SENTENCE))
            {
                return;
            }
            eprintln!("[CLX] voice: idle for {:?} → stopping otoji", this.idle);
            voice_otoji::notify_tray(TrayState::Idle);
            this.ptt.leave_text();
            this.forget_otoji();
            this.otoji.stop();
            let has_window = |pid| this.platform.pid_has_window(pid);
            while is_idle() && !voice_otoji::stop_tray_if_idle(is_idle, has_window) {
                std::thread::sleep(this.idle);
            }
        });
    }
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    let thread = std::thread::Builder::new().name(name.into());
    if let Err(e) = thread.spawn(work) {
        eprintln!("[CLX] voice: no thread for {name}: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::ClxEngine;
    use crate::test_platform::{Call, MockPlatform};
    use std::path::PathBuf;

    fn voice(found: Result<PathBuf, u64>) -> (Arc<VoiceModule>, Arc<MockPlatform>) {
        voice_with(found, Duration::from_millis(600))
    }

    fn voice_with(
        found: Result<PathBuf, u64>,
        idle: Duration,
    ) -> (Arc<VoiceModule>, Arc<MockPlatform>) {
        let log = Arc::new(MockPlatform::new());
        let platform: Arc<dyn Platform> = Arc::clone(&log) as _;
        let setup = VoiceSetup::new(move |_| found.clone(), |_| panic!("nobody has said yes"));
        let _ = setup.look();
        let voice = VoiceModule::with(platform, &ClxConfig::default(), Arc::new(setup), idle);
        (voice, log)
    }

    fn wait_until(what: &str, is_so: impl Fn() -> bool) {
        let begin = Instant::now();
        while !is_so() {
            assert!(begin.elapsed().as_secs() < 10, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn shows(log: &MockPlatform, part: &str) -> bool {
        let is_it =
            |call: &Call| matches!(call, Call::UpdateVoiceSubtitle(text) if text.contains(part));
        log.count(is_it) > 0
    }

    fn tap(voice: &Arc<VoiceModule>) {
        voice.on_key_down(KeyCode::V);
        voice.on_key_up(KeyCode::V);
    }

    /// Else the next tap makes a double tap.
    fn wait_after_tap() {
        std::thread::sleep(Duration::from_millis(600));
    }

    #[test]
    fn without_otoji_v_only_offers_to_install_it() {
        let (voice, log) = voice(Err(177));
        assert!(voice.on_key_down(KeyCode::V));
        assert!(voice.on_key_up(KeyCode::V));
        wait_until("no offer", || shows(&log, "177 MB"));
        // Neither push-to-talk nor the subtitles have begun, and nothing is typed.
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(log.calls().len(), 2, "{:?}", log.calls());
        assert_eq!(log.calls()[0], Call::ShowVoiceOverlay);
        assert!(!voice.is_note_active());
        assert!(!voice.ptt.is_active());
    }

    #[test]
    fn other_keys_are_not_for_voice() {
        let (voice, log) = voice(Err(177));
        assert!(!voice.on_key_down(KeyCode::H));
        assert!(!voice.on_key_up(KeyCode::H));
        assert_eq!(log.calls(), []);
    }

    /// Repeat a test with fast keys until this computer was fast enough for it.
    fn with_fast_keys(mut test: impl FnMut() -> bool) {
        assert!((0..30).any(|_| test()), "this computer is too slow");
    }

    #[test]
    fn a_v_soon_after_a_space_is_a_letter() {
        // Whether otoji is there or not, V must neither open the microphone nor the overlay.
        for found in [Ok("/x/otoji".into()), Err(177)] {
            with_fast_keys(|| {
                let (voice, log) = voice(found.clone());
                let begin = Instant::now();
                voice.on_space(true);
                voice.on_key_down(KeyCode::V);
                voice.on_space(false);
                voice.on_key_up(KeyCode::V);
                let is_fast = begin.elapsed() < TAP / 2;
                std::thread::sleep(TAP + TAP / 2);
                let is_shown = |call: &Call| matches!(call, Call::ShowVoiceOverlay);
                if is_fast {
                    assert_eq!(log.count(is_shown), 0, "{:?}", log.calls());
                    assert!(!voice.is_note_active() && !voice.ptt.is_active());
                }
                is_fast
            });
        }
    }

    #[test]
    fn the_engine_tells_a_letter_from_a_command_that_is_held_longer_than_space() {
        with_fast_keys(|| {
            let log = Arc::new(MockPlatform::new());
            let config = ClxConfig {
                use_space: true,
                ..Default::default()
            };
            let engine = ClxEngine::with_config(Arc::clone(&log) as _, config);
            let is_shown = || shows(&log, "Voice input needs otoji");
            let begin = Instant::now();
            engine.on_key_event(KeyCode::Space, true);
            engine.on_key_event(KeyCode::V, true);
            engine.on_key_event(KeyCode::Space, false);
            engine.on_key_event(KeyCode::V, false);
            if begin.elapsed() >= TAP / 2 {
                return false;
            }
            std::thread::sleep(TAP + TAP / 2);
            assert!(!is_shown(), "{:?}", log.calls());

            engine.on_key_event(KeyCode::Space, true);
            engine.on_key_event(KeyCode::V, true);
            engine.on_key_event(KeyCode::Space, false);
            wait_until("no offer", is_shown);
            engine.on_key_event(KeyCode::V, false);
            true
        });
    }

    #[test]
    fn a_press_whose_release_is_not_seen_starts_no_subtitles() {
        let (voice, _log) = voice(Ok("/x/otoji".into()));
        voice.on_key_down(KeyCode::V);
        voice.let_go();
        assert!(!voice.is_note_active() && !voice.ptt.is_active());
        voice.let_go();
        assert!(!voice.is_note_active());
    }

    #[test]
    fn an_otoji_that_does_not_start_says_so_and_the_next_press_tries_again() {
        // Tests start no otoji, so this one does not start.
        let (voice, log) = voice(Ok("/x/otoji".into()));
        voice.on_key_down(KeyCode::V);
        wait_until("no message", || shows(&log, "otoji did not start"));
        assert!(!voice.ptt.is_active());
        log.clear();
        voice.on_key_up(KeyCode::V);
        let hides = || log.count(|call| *call == Call::HideVoiceOverlay);
        assert_eq!(hides(), 0, "the message stays");
        assert!(!voice.is_note_active());
        voice.on_key_down(KeyCode::V);
        wait_until("no second try", || shows(&log, "otoji did not start"));
    }

    /// With programs in the place of otoji that do nothing.
    #[cfg(unix)]
    mod running {
        use super::*;
        use crate::modules::voice_ptt_test::tests::{commands, next};

        fn pretend_that_otoji_runs(voice: &VoiceModule) {
            let mut sleep = std::process::Command::new("/bin/sleep");
            let sleep = sleep.arg("60").spawn().unwrap();
            voice.otoji.pretend(sleep, "/nowhere".into());
        }

        #[test]
        fn a_tap_starts_and_stops_the_subtitles_and_then_the_microphone_closes() {
            let (voice, log) = voice(Ok("/x/otoji".into()));
            voice.ptt.set_placeholder_delay_ms(60_000); // However slow this computer is.
            pretend_that_otoji_runs(&voice);
            tap(&voice);
            assert!(voice.is_note_active());
            let shown = Call::SetPttTrayState(PttTrayState::NoteMode);
            assert_eq!(log.calls().last(), Some(&shown));
            voice.ptt.on_ptt_final(""); // The answer of otoji to the tap.
            assert_eq!(log.calls().last(), Some(&shown));
            std::thread::sleep(Duration::from_millis(1500));
            assert!(voice.otoji.is_running(), "the subtitles are on");
            tap(&voice);
            assert!(!voice.is_note_active());
            assert!(voice.otoji.is_running(), "it stays for the next press");
            wait_until("the microphone stays open", || !voice.otoji.is_running());
        }

        #[test]
        fn a_hold_leaves_the_subtitles_alone_and_then_the_microphone_closes() {
            let (voice, _log) = voice(Ok("/x/otoji".into()));
            voice.ptt.set_placeholder_delay_ms(10);
            pretend_that_otoji_runs(&voice);
            voice.on_key_down(KeyCode::V);
            std::thread::sleep(Duration::from_millis(100));
            voice.on_key_up(KeyCode::V);
            assert!(!voice.is_note_active());
            wait_until("the microphone stays open", || !voice.otoji.is_running());
        }

        #[test]
        fn a_double_tap_leaves_the_subtitles_as_they_were_and_the_next_tap_ends_it() {
            for before in [false, true] {
                let (voice, log) = voice(Ok("/x/otoji".into()));
                voice.ptt.set_placeholder_delay_ms(60_000);
                pretend_that_otoji_runs(&voice);
                if before {
                    tap(&voice);
                    wait_after_tap();
                }
                tap(&voice);
                assert_eq!(voice.is_note_active(), !before);
                tap(&voice);
                assert!(voice.ptt.is_locked());
                assert_eq!(voice.is_note_active(), before);
                let records = Call::SetPttTrayState(PttTrayState::Recording);
                assert_eq!(log.calls().last(), Some(&records));
                std::thread::sleep(Duration::from_millis(900));
                assert!(voice.otoji.is_running(), "it listens on");
                tap(&voice);
                assert!(!voice.ptt.is_locked());
                assert_eq!(voice.is_note_active(), before);
                if !before {
                    assert_eq!(log.calls().last(), Some(&Call::HideVoiceOverlay));
                    wait_until("the microphone stays open", || !voice.otoji.is_running());
                }
            }
        }

        #[test]
        fn otoji_runs_until_the_last_text_has_come_however_late_that_is() {
            let (voice, _log) = voice(Ok("/x/otoji".into()));
            voice.ptt.set_placeholder_delay_ms(10);
            let commands = commands(&voice.otoji, "late-stop");
            voice.ptt.set_mic_ready();
            voice.on_key_down(KeyCode::V);
            assert_eq!(next(&commands), "PTT_START");
            std::thread::sleep(Duration::from_millis(100));
            voice.on_key_up(KeyCode::V);
            while next(&commands) != "PTT_END" {}
            std::thread::sleep(Duration::from_secs(3));
            assert!(voice.otoji.is_running(), "the text is lost");
            voice.ptt.on_ptt_final("late");
            wait_until("the microphone stays open", || !voice.otoji.is_running());
            assert!(!voice.ptt.is_active());
        }

        #[test]
        fn otoji_writes_down_what_it_hears_only_for_the_subtitles() {
            let (voice, _log) = voice_with(Ok("/x/otoji".into()), Duration::from_secs(60));
            voice.ptt.set_placeholder_delay_ms(60_000);
            let commands = commands(&voice.otoji, "standby");
            voice.ptt.set_mic_ready();
            let expect = |wanted: [&str; 3]| {
                let got = [(); 3].map(|_| next(&commands));
                assert_eq!(got, wanted);
            };
            // It starts in standby.
            voice.on_news(News::Ready);
            tap(&voice);
            expect(["PTT_START", "PTT_END", "RESUME"]);
            // The subtitles were switched on before it could take commands.
            voice.on_news(News::Ready);
            assert_eq!(next(&commands), "RESUME");
            wait_after_tap();
            let end = Instant::now();
            tap(&voice);
            expect(["PTT_START", "PTT_END", "STANDBY"]);
            assert!(end.elapsed() >= LAST_SENTENCE, "the last sentence is lost");
            assert!(commands.try_recv().is_err());
        }

        #[test]
        fn the_subtitles_end_with_otoji_and_stay_when_it_hears_something_after_all() {
            let (voice, log) = voice(Ok("/x/otoji".into()));
            voice.ptt.set_placeholder_delay_ms(60_000);
            pretend_that_otoji_runs(&voice);
            tap(&voice);
            assert!(voice.is_note_active());
            voice.otoji.stop();
            voice.on_news(News::Ended {
                was_ready: true,
                why: String::new(),
            });
            assert!(!voice.is_note_active());
            assert_eq!(log.calls().last(), Some(&Call::HideVoiceOverlay));

            wait_after_tap();
            pretend_that_otoji_runs(&voice);
            tap(&voice);
            assert!(voice.is_note_active());
            let silent = Arc::clone(&voice);
            std::thread::spawn(move || silent.on_news(News::Silence));
            wait_until("no message", || shows(&log, "Privacy & Security"));
            assert!(voice.setup.is_shown());
            voice.on_news(News::Speech);
            assert!(voice.is_note_active());
            assert!(!voice.setup.is_shown());
        }
    }
}
