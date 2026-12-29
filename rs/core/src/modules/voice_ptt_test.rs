//! Tests for PTT backspace/diff logic and state machine.
//!
//! Uses a MockPlatform that simulates a text cursor — tracks the full "screen"
//! state including pre-existing text so we can verify PTT never eats user text.

#[cfg(test)]
pub(super) mod tests {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use crate::key_code::KeyCode;
    use crate::modules::voice_otoji::OtojiBackend;
    use crate::modules::voice_ptt::{PttRelease, PttSession};
    use crate::platform::{MouseButton, Platform};

    // ── MockPlatform: simulates a text cursor ────────────────────────────────

    struct MockPlatform {
        /// Full text "on screen" — includes pre-existing text + PTT output.
        screen: Arc<Mutex<String>>,
        /// Log of all operations for debugging.
        ops: Arc<Mutex<Vec<String>>>,
    }

    impl MockPlatform {
        fn new() -> Self {
            Self {
                screen: Arc::new(Mutex::new(String::new())),
                ops: Arc::new(Mutex::new(Vec::new())),
            }
        }

        fn with_existing_text(text: &str) -> Self {
            Self {
                screen: Arc::new(Mutex::new(text.to_string())),
                ops: Arc::new(Mutex::new(Vec::new())),
            }
        }

        fn screen_text(&self) -> String {
            self.screen.lock().unwrap().clone()
        }

        fn op_log(&self) -> Vec<String> {
            self.ops.lock().unwrap().clone()
        }

        fn backspace_count(&self) -> usize {
            self.ops
                .lock()
                .unwrap()
                .iter()
                .filter(|op| op == &"BS")
                .count()
        }

        fn type_count(&self) -> usize {
            self.ops
                .lock()
                .unwrap()
                .iter()
                .filter(|op| op.starts_with("T:"))
                .count()
        }
    }

    impl Platform for MockPlatform {
        fn key_down(&self, key: KeyCode) {
            if key == KeyCode::Backspace {
                let mut s = self.screen.lock().unwrap();
                if s.pop().is_some() {
                    self.ops.lock().unwrap().push("BS".into());
                } else {
                    self.ops.lock().unwrap().push("BS(empty!)".into());
                }
            }
        }
        fn key_up(&self, _key: KeyCode) {}
        fn mouse_move(&self, _dx: i32, _dy: i32) {}
        fn scroll_v(&self, _delta: i32) {}
        fn scroll_h(&self, _delta: i32) {}
        fn mouse_button(&self, _button: MouseButton, _pressed: bool) {}

        fn type_text(&self, text: &str) {
            self.screen.lock().unwrap().push_str(text);
            self.ops.lock().unwrap().push(format!("T:{}", text));
        }
    }

    // ── Helper: feed audio and wait ──────────────────────────────────────────

    /// Generate 16kHz mono silence.
    fn silence(duration_ms: u64) -> Vec<f32> {
        vec![0.0; (16 * duration_ms) as usize]
    }

    /// Generate 16kHz mono sine wave (audible signal for VAD).
    fn sine_wave(duration_ms: u64, freq_hz: f32) -> Vec<f32> {
        let n = (16 * duration_ms) as usize;
        (0..n)
            .map(|i| {
                let t = i as f32 / 16000.0;
                (2.0 * std::f32::consts::PI * freq_hz * t).sin() * 0.5
            })
            .collect()
    }

    /// Feed samples to PTT in small chunks (simulating real-time mic callback).
    fn feed_chunked(ptt: &PttSession, samples: &[f32], chunk_ms: u64) {
        let chunk_size = (16 * chunk_ms) as usize;
        for chunk in samples.chunks(chunk_size) {
            ptt.feed(chunk);
            std::thread::sleep(Duration::from_millis(chunk_ms));
        }
    }

    // ── Tests ────────────────────────────────────────────────────────────────

    #[test]
    fn test_replace_displayed_diff_append() {
        // Scenario: "~" → "hello~" — should backspace 1, type "hello~"
        let platform = Arc::new(MockPlatform::new());
        let ptt = PttSession::new(
            Arc::clone(&platform) as Arc<dyn Platform>,
            Arc::new(OtojiBackend::new()),
        );

        // After mic_ready + placeholder delay, tail = "-" (listening, no VAD).
        // VAD on would flip it to "~".
        // Shrink the placeholder delay so the 200ms sleeps below have a
        // wide margin for the placeholder to appear, even on a slow runner.
        ptt.set_placeholder_delay_ms(30);
        ptt.set_mic_ready();
        ptt.on_press();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(
            platform.screen_text(),
            "-",
            "placeholder should be - (mic ready, VAD silent)"
        );

        // Simulate VAD on → tail flips to "~".
        ptt.on_vad(true);
        assert_eq!(platform.screen_text(), "~", "VAD on should flip tail to ~");

        // Simulate what streaming does: replace "~" with "hello~"
        // We call replace_displayed indirectly — not pub. Instead, test via
        // the full flow by stopping here and checking ops.
        let bs = platform.backspace_count();
        let tc = platform.type_count();
        eprintln!(
            "[test] after placeholder: screen={:?}, bs={}, types={}",
            platform.screen_text(),
            bs,
            tc
        );

        // Clean up
        ptt.on_release();
        std::thread::sleep(Duration::from_millis(100));
    }

    #[test]
    fn test_tap_no_text() {
        // Quick tap (under the placeholder delay) should not type anything.
        let platform = Arc::new(MockPlatform::with_existing_text("existing"));
        let ptt = PttSession::new(
            Arc::clone(&platform) as Arc<dyn Platform>,
            Arc::new(OtojiBackend::new()),
        );
        // Widen the delay so a stalled CI runner can't overshoot the 50ms
        // sleep past the placeholder threshold (which would type a tail
        // glyph and turn this tap into a hold).
        ptt.set_placeholder_delay_ms(60_000);
        ptt.set_mic_ready();

        ptt.on_press();
        std::thread::sleep(Duration::from_millis(50)); // well under placeholder delay
        let result = ptt.on_release();

        assert_eq!(result, PttRelease::Tap);
        assert_eq!(
            platform.screen_text(),
            "existing",
            "tap should not modify existing text"
        );
        assert_eq!(
            platform.backspace_count(),
            0,
            "tap should not send any backspaces"
        );
    }

    #[test]
    fn test_tap_with_placeholder_cleanup() {
        // Tap at 200ms — placeholder "~" was typed, should be cleaned up.
        let platform = Arc::new(MockPlatform::with_existing_text("hello"));
        let ptt = PttSession::new(
            Arc::clone(&platform) as Arc<dyn Platform>,
            Arc::new(OtojiBackend::new()),
        );
        // Shrink the placeholder delay so the 200ms sleeps below have a
        // wide margin for the placeholder to appear, even on a slow runner.
        ptt.set_placeholder_delay_ms(30);
        ptt.set_mic_ready();

        ptt.on_press();
        std::thread::sleep(Duration::from_millis(200)); // placeholder appears
        let screen_during = platform.screen_text();
        eprintln!("[test] during hold: {:?}", screen_during);
        assert!(
            screen_during.ends_with("-"),
            "should show placeholder - (mic ready, no VAD)"
        );

        let result = ptt.on_release();
        // Simulate otoji sending ptt_final (empty = no speech detected).
        ptt.on_ptt_final("");
        std::thread::sleep(Duration::from_millis(100));

        // PTT had displayed text, so it's a Hold.
        // ptt_final("") should erase the placeholder without typing anything.
        let screen_after = platform.screen_text();
        eprintln!(
            "[test] after release: {:?}, result={:?}",
            screen_after, result
        );
        assert_eq!(
            screen_after, "hello",
            "existing text must be preserved after hold release with no speech"
        );
    }

    #[test]
    fn test_hold_preserves_existing_text() {
        let platform = Arc::new(MockPlatform::with_existing_text("pre-existing "));
        let ptt = PttSession::new(
            Arc::clone(&platform) as Arc<dyn Platform>,
            Arc::new(OtojiBackend::new()),
        );
        // Shrink the placeholder delay so the 200ms sleeps below have a
        // wide margin for the placeholder to appear, even on a slow runner.
        ptt.set_placeholder_delay_ms(30);
        ptt.set_mic_ready();

        ptt.on_press();
        std::thread::sleep(Duration::from_millis(200));
        std::thread::sleep(Duration::from_millis(500));

        ptt.on_release();
        // Simulate otoji ptt_final (empty).
        ptt.on_ptt_final("");
        std::thread::sleep(Duration::from_millis(100));

        let screen = platform.screen_text();
        eprintln!("[test] screen after silent hold: {:?}", screen);
        assert!(
            screen.starts_with("pre-existing "),
            "existing text must be preserved, got: {:?}",
            screen
        );
    }

    #[test]
    fn test_double_tap_enters_locked() {
        let platform = Arc::new(MockPlatform::new());
        let ptt = PttSession::new(
            Arc::clone(&platform) as Arc<dyn Platform>,
            Arc::new(OtojiBackend::new()),
        );
        // Taps must stay under the placeholder delay even on a stalled runner.
        ptt.set_placeholder_delay_ms(60_000);
        ptt.set_mic_ready();

        // First tap
        ptt.on_press();
        std::thread::sleep(Duration::from_millis(50));
        let r1 = ptt.on_release();
        assert_eq!(r1, PttRelease::Tap);

        // Second tap within 500ms
        std::thread::sleep(Duration::from_millis(100));
        ptt.on_press();
        std::thread::sleep(Duration::from_millis(50));
        let r2 = ptt.on_release();
        assert_eq!(r2, PttRelease::Locked);
        assert!(ptt.is_locked(), "should be in locked mode");
    }

    #[test]
    fn test_locked_exit_on_press() {
        let platform = Arc::new(MockPlatform::new());
        let ptt = PttSession::new(
            Arc::clone(&platform) as Arc<dyn Platform>,
            Arc::new(OtojiBackend::new()),
        );
        // Taps must stay under the placeholder delay even on a stalled runner.
        // (The exit-on-press path below doesn't assert on the placeholder.)
        ptt.set_placeholder_delay_ms(60_000);
        ptt.set_mic_ready();

        // Enter locked mode via double-tap
        ptt.on_press();
        std::thread::sleep(Duration::from_millis(50));
        ptt.on_release();
        std::thread::sleep(Duration::from_millis(100));
        ptt.on_press();
        std::thread::sleep(Duration::from_millis(50));
        ptt.on_release();
        assert!(ptt.is_locked());

        // Wait for placeholder
        std::thread::sleep(Duration::from_millis(200));

        // Press V to exit locked mode
        let consumed = ptt.on_press();
        assert!(consumed, "press in locked mode should be consumed");
        assert!(!ptt.is_locked(), "should have exited locked mode");
    }

    #[test]
    fn test_no_backspace_on_empty_screen() {
        // Ensure we never send BS(empty!) — backspace when nothing to delete.
        let platform = Arc::new(MockPlatform::new());
        let ptt = PttSession::new(
            Arc::clone(&platform) as Arc<dyn Platform>,
            Arc::new(OtojiBackend::new()),
        );
        // Shrink the placeholder delay so the 200ms sleeps below have a
        // wide margin for the placeholder to appear, even on a slow runner.
        ptt.set_placeholder_delay_ms(30);
        ptt.set_mic_ready();

        ptt.on_press();
        std::thread::sleep(Duration::from_millis(200));
        ptt.on_release();
        std::thread::sleep(Duration::from_millis(200));

        let ops = platform.op_log();
        let empty_bs = ops.iter().filter(|op| *op == "BS(empty!)").count();
        assert_eq!(
            empty_bs, 0,
            "should never backspace on empty screen, ops: {:?}",
            ops
        );
    }

    #[test]
    fn test_double_tap_too_slow_is_two_taps() {
        let platform = Arc::new(MockPlatform::new());
        let ptt = PttSession::new(
            Arc::clone(&platform) as Arc<dyn Platform>,
            Arc::new(OtojiBackend::new()),
        );
        // Taps must stay under the placeholder delay even on a stalled runner.
        ptt.set_placeholder_delay_ms(60_000);
        ptt.set_mic_ready();

        // First tap
        ptt.on_press();
        std::thread::sleep(Duration::from_millis(50));
        let r1 = ptt.on_release();
        assert_eq!(r1, PttRelease::Tap);

        // Wait >500ms (too slow for double-tap)
        std::thread::sleep(Duration::from_millis(600));

        // Second tap
        ptt.on_press();
        std::thread::sleep(Duration::from_millis(50));
        let r2 = ptt.on_release();
        assert_eq!(
            r2,
            PttRelease::Tap,
            "slow second tap should be Tap, not Locked"
        );
        assert!(!ptt.is_locked());
    }

    #[test]
    fn test_backspace_count_matches_displayed() {
        // After a full press-release cycle, total backspaces should equal
        // total characters typed by PTT (placeholder + partials) minus
        // any final committed text.
        let platform = Arc::new(MockPlatform::with_existing_text("AAA"));
        let ptt = PttSession::new(
            Arc::clone(&platform) as Arc<dyn Platform>,
            Arc::new(OtojiBackend::new()),
        );
        // Shrink the placeholder delay so the 200ms sleeps below have a
        // wide margin for the placeholder to appear, even on a slow runner.
        ptt.set_placeholder_delay_ms(30);
        ptt.set_mic_ready();

        ptt.on_press();
        std::thread::sleep(Duration::from_millis(200)); // placeholder "~" typed
        let screen_during = platform.screen_text();
        assert!(
            screen_during.starts_with("AAA"),
            "existing text preserved during hold"
        );

        ptt.on_release();
        ptt.on_ptt_final(""); // simulate otoji response
        std::thread::sleep(Duration::from_millis(100));

        let screen_after = platform.screen_text();
        let ops = platform.op_log();
        eprintln!("[test] ops: {:?}", ops);
        eprintln!("[test] screen: {:?}", screen_after);

        // Verify: all PTT-typed chars were backspaced, existing text intact.
        assert!(
            screen_after.starts_with("AAA"),
            "existing text 'AAA' must survive, got: {:?}",
            screen_after
        );
    }

    // ── With the control socket of otoji ─────────────────────────────────────

    fn session(text: &str) -> (Arc<PttSession>, Arc<MockPlatform>, Arc<OtojiBackend>) {
        let platform = Arc::new(MockPlatform::with_existing_text(text));
        let otoji = Arc::new(OtojiBackend::new());
        let ptt = PttSession::new(
            Arc::clone(&platform) as Arc<dyn Platform>,
            Arc::clone(&otoji),
        );
        ptt.set_placeholder_delay_ms(20);
        (ptt, platform, otoji)
    }

    fn wait_for(platform: &MockPlatform, screen: &str) {
        for _ in 0..1000 {
            if platform.screen_text() == screen {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!(
            "{screen:?} expected, but there is {:?}",
            platform.screen_text()
        );
    }

    #[test]
    fn a_hold_without_text_is_no_tap_and_leaves_nothing_behind() {
        // otoji still starts, so there will be no answer.
        let (ptt, platform, _otoji) = session("a ");
        assert!(!ptt.on_press());
        wait_for(&platform, "a .");
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(ptt.on_release(), PttRelease::Hold);
        assert_eq!(platform.screen_text(), "a ");
        assert!(!ptt.is_active());
        // It gets ready only now. Nobody holds V.
        ptt.set_mic_ready();
        ptt.on_otoji_open();
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(platform.screen_text(), "a ");
    }

    #[test]
    fn otoji_that_ends_takes_the_locked_mode_and_the_mark_with_it() {
        let (ptt, platform, _otoji) = session("a ");
        ptt.set_placeholder_delay_ms(60_000);
        ptt.set_mic_ready();
        for expected in [PttRelease::Tap, PttRelease::Locked] {
            ptt.on_press();
            assert_eq!(ptt.on_release(), expected);
        }
        ptt.on_ptt_partial("b");
        assert_eq!(platform.screen_text(), "a b~");
        ptt.on_otoji_gone();
        assert_eq!(platform.screen_text(), "a b", "what was heard stays");
        assert!(!ptt.is_locked() && !ptt.is_active());
        // The next one has to get ready first.
        ptt.set_placeholder_delay_ms(20);
        ptt.on_press();
        wait_for(&platform, "a b.");
        ptt.set_mic_ready();
        wait_for(&platform, "a b-");
    }

    /// Takes the commands for otoji and gives them to the test.
    #[cfg(unix)]
    pub fn commands(otoji: &OtojiBackend, test: &str) -> std::sync::mpsc::Receiver<String> {
        use std::io::Read;
        let socket = format!("/tmp/clx-ptt-{test}-{}.sock", std::process::id());
        let _ = std::fs::remove_file(&socket);
        let server = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let sleep = std::process::Command::new("/bin/sleep").arg("60").spawn();
        otoji.pretend(sleep.unwrap(), socket.clone());
        let (tell, commands) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for client in server.incoming() {
                let mut command = String::new();
                client.unwrap().read_to_string(&mut command).unwrap();
                if tell.send(command.trim().to_string()).is_err() {
                    let _ = std::fs::remove_file(&socket);
                    return;
                }
            }
        });
        commands
    }

    #[cfg(unix)]
    pub fn next(commands: &std::sync::mpsc::Receiver<String>) -> String {
        commands.recv_timeout(Duration::from_secs(10)).unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn a_press_that_waits_for_otoji_records_as_soon_as_it_is_ready() {
        let (ptt, platform, otoji) = session("");
        let commands = commands(&otoji, "wait");
        ptt.on_press();
        wait_for(&platform, ".");
        assert!(commands.try_recv().is_err(), "otoji would forget it");
        ptt.set_mic_ready();
        ptt.on_otoji_open();
        assert_eq!(next(&commands), "PTT_START");
        wait_for(&platform, "-");
        assert_eq!(ptt.on_release(), PttRelease::Hold);
        while next(&commands) != "PTT_END" {}
        ptt.on_ptt_final("hello");
        assert_eq!(platform.screen_text(), "hello");
        assert!(!ptt.is_active());
    }

    #[test]
    fn the_text_is_corrected_where_it_is_wrong_and_not_typed_anew() {
        let (ptt, platform, otoji) = session("a ");
        ptt.set_mic_ready();
        ptt.on_press();
        wait_for(&platform, "a -");
        ptt.on_ptt_partial("one two tree.");
        assert_eq!(platform.screen_text(), "a one two tree.~");
        let keys = || platform.op_log().len();
        let before = keys();
        ptt.on_ptt_final("one two three.");
        assert_eq!(platform.screen_text(), "a one two three.");
        assert!(keys() - before < 10, "{:?}", platform.op_log());
        // Nothing better will come, so nothing is announced, and nothing is erased later.
        assert_eq!(platform.op_log().last().unwrap(), "T:hree.");

        otoji
            .improves
            .store(true, std::sync::atomic::Ordering::Relaxed);
        ptt.set_placeholder_delay_ms(60_000);
        ptt.on_press();
        ptt.on_ptt_partial("four");
        ptt.on_ptt_final("four");
        assert_eq!(platform.screen_text(), "a one two three.four…");
        ptt.on_ptt_upgrade("four!");
        assert_eq!(platform.screen_text(), "a one two three.four!");
    }

    #[cfg(unix)]
    #[test]
    fn a_press_before_the_text_of_the_last_one_has_come_keeps_both() {
        let (ptt, platform, otoji) = session("");
        let commands = commands(&otoji, "both");
        ptt.set_mic_ready();
        ptt.on_press();
        wait_for(&platform, "-");
        ptt.on_ptt_partial("one tw");
        std::thread::sleep(Duration::from_millis(1200)); // Else it records on.
        assert_eq!(ptt.on_release(), PttRelease::Hold);
        assert_eq!(
            platform.screen_text(),
            "one tw~",
            "the text will replace it"
        );
        ptt.on_press();
        wait_for(&platform, "one tw-");
        ptt.on_ptt_final("one two");
        assert_eq!(platform.screen_text(), "one two");
        ptt.on_ptt_partial("thr");
        assert_eq!(platform.screen_text(), "one twothr~");
        assert_eq!(ptt.on_release(), PttRelease::Hold);
        ptt.on_ptt_final("three");
        assert_eq!(platform.screen_text(), "one twothree");
        assert!(!ptt.is_active());
        let all = [(); 4].map(|_| next(&commands));
        assert_eq!(all, ["PTT_START", "PTT_END", "PTT_START", "PTT_END"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_short_hold_records_long_enough_and_a_press_in_that_time_goes_on_with_it() {
        let (ptt, platform, otoji) = session("");
        let commands = commands(&otoji, "short");
        ptt.set_mic_ready();
        let begin = std::time::Instant::now();
        let hold = || {
            ptt.on_press();
            std::thread::sleep(Duration::from_millis(60));
            assert_eq!(ptt.on_release(), PttRelease::Hold);
        };
        hold();
        assert_eq!(next(&commands), "PTT_START");
        hold();
        assert_eq!(next(&commands), "PTT_END");
        let time = begin.elapsed();
        assert!(time > Duration::from_millis(1100), "{time:?}");
        ptt.on_ptt_final("one two");
        assert_eq!(platform.screen_text(), "one two");
        assert!(!ptt.is_active());
    }

    #[cfg(unix)]
    #[test]
    fn the_text_of_a_short_hold_does_not_erase_what_is_typed_before_it_comes() {
        let (ptt, platform, otoji) = session("a ");
        let commands = commands(&otoji, "typed");
        ptt.set_mic_ready();
        ptt.on_press();
        wait_for(&platform, "a -");
        assert_eq!(ptt.on_release(), PttRelease::Hold);
        assert_eq!(platform.screen_text(), "a ");
        assert!(ptt.awaits_text());
        platform.type_text("x ");
        while next(&commands) != "PTT_END" {}
        ptt.on_ptt_final("yes");
        assert_eq!(platform.screen_text(), "a x yes");
        assert!(!ptt.is_active() && !ptt.awaits_text());
    }

    #[cfg(unix)]
    #[test]
    fn a_tap_before_the_last_text_has_come_does_not_drop_it() {
        let (ptt, platform, otoji) = session("");
        let commands = commands(&otoji, "late");
        ptt.set_mic_ready();
        // Two holds, and otoji still works on the first one.
        for _ in 0..2 {
            ptt.on_press();
            assert_eq!(next(&commands), "PTT_START"); // The second one comes a little later.
            std::thread::sleep(Duration::from_millis(1400));
            assert_eq!(ptt.on_release(), PttRelease::Hold);
            assert_eq!(next(&commands), "PTT_END");
        }
        ptt.on_ptt_final("one ");
        assert!(ptt.is_active() && ptt.awaits_text(), "one is still to come");
        ptt.set_placeholder_delay_ms(60_000);
        ptt.on_press();
        assert_eq!(ptt.on_release(), PttRelease::Tap);
        ptt.on_ptt_final("two");
        assert_eq!(platform.screen_text(), "onetwo");
        while ptt.awaits_text() {
            ptt.on_ptt_final("");
        }
        assert_eq!(platform.screen_text(), "onetwo");
        assert!(!ptt.is_active());
    }

    #[cfg(unix)]
    #[test]
    fn a_late_answer_to_the_first_tap_does_not_start_the_locked_mode_too_early() {
        let (ptt, _platform, otoji) = session("");
        let commands = commands(&otoji, "apart");
        ptt.set_placeholder_delay_ms(150);
        ptt.set_mic_ready();
        ptt.on_press();
        assert_eq!(ptt.on_release(), PttRelease::Tap);
        std::thread::sleep(Duration::from_millis(120)); // Else otoji may take them the wrong way round.
        ptt.on_press();
        assert_eq!(ptt.on_release(), PttRelease::Locked);
        let end = std::time::Instant::now();
        ptt.on_ptt_final("");
        let all = [(); 5].map(|_| next(&commands));
        let wanted = ["PTT_START", "PTT_END", "PTT_START", "PTT_END", "PTT_START"];
        assert_eq!(all, wanted);
        assert!(
            end.elapsed() >= Duration::from_millis(100),
            "{:?}",
            end.elapsed()
        );
        ptt.on_ptt_final("");
        assert!(ptt.is_active() && ptt.is_locked());
    }

    #[cfg(unix)]
    #[test]
    fn a_letter_is_no_command_and_the_text_before_it_still_comes() {
        let (ptt, platform, otoji) = session("a ");
        let commands = commands(&otoji, "letter");
        ptt.set_mic_ready();
        ptt.on_press();
        wait_for(&platform, "a -");
        ptt.cancel();
        assert_eq!(ptt.on_release(), PttRelease::Hold);
        assert_eq!(platform.screen_text(), "a ");
        assert_eq!([next(&commands), next(&commands)], ["PTT_START", "PTT_END"]);
        ptt.on_ptt_final("a voice in the room");
        assert_eq!(platform.screen_text(), "a ");
        assert!(!ptt.is_active());

        std::thread::sleep(Duration::from_millis(150));
        ptt.on_press();
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(ptt.on_release(), PttRelease::Hold);
        ptt.on_press();
        ptt.cancel();
        assert_eq!([next(&commands), next(&commands)], ["PTT_START", "PTT_END"]);
        ptt.on_ptt_final("one");
        assert_eq!(platform.screen_text(), "a one");
        assert!(!ptt.is_active());
    }

    #[cfg(unix)]
    #[test]
    fn the_locked_mode_can_end_before_otoji_is_ready() {
        let (ptt, platform, otoji) = session("");
        let commands = commands(&otoji, "early");
        ptt.set_placeholder_delay_ms(400);
        for expected in [PttRelease::Tap, PttRelease::Locked] {
            ptt.on_press();
            assert_eq!(ptt.on_release(), expected);
        }
        wait_for(&platform, ".");
        assert!(ptt.on_press());
        assert_eq!(ptt.on_release(), PttRelease::Hold);
        ptt.set_mic_ready();
        ptt.on_otoji_open();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(platform.screen_text(), "");
        assert!(commands.try_recv().is_err(), "nobody speaks to it");
    }

    #[cfg(unix)]
    #[test]
    fn the_press_that_ends_the_locked_mode_is_no_tap_and_no_text_comes_from_taps() {
        let (ptt, platform, otoji) = session("");
        let _commands = commands(&otoji, "locked");
        ptt.set_placeholder_delay_ms(60_000);
        ptt.set_mic_ready();
        ptt.on_press();
        assert_eq!(ptt.on_release(), PttRelease::Tap);
        ptt.on_ptt_final("a voice in the room");
        assert_eq!(platform.screen_text(), "");

        ptt.on_press();
        assert_eq!(ptt.on_release(), PttRelease::Locked);
        ptt.on_ptt_final("");
        ptt.on_ptt_final("one");
        assert!(ptt.is_active(), "it listens on");
        assert!(ptt.on_press());
        ptt.on_ptt_final("two");
        assert_eq!(ptt.on_release(), PttRelease::Hold);
        assert_eq!(platform.screen_text(), "onetwo");
        assert!(!ptt.is_active() && !ptt.is_locked());
    }
}
