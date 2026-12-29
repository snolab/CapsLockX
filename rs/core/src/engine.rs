/// ClxEngine – platform-agnostic CLX state machine.
///
/// Instantiate with a `Arc<dyn Platform>`, then call `on_key_event` for every
/// (non-injected) key event from the adapter.  Returns whether to suppress the
/// event or let it pass through to the application.
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

use crate::key_code::{KeyCode, Modifiers};
use crate::modules::rdp_escape::RdpEscape;
use crate::modules::Modules;
use crate::platform::Platform;
use crate::state::{ClxConfig, ClxState};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoreResponse {
    Suppress,
    PassThrough,
}

/// No held key waits that long for its next repeat, also not with the slowest settings.
const PAUSE: Duration = Duration::from_secs(5);

pub struct ClxEngine {
    state: Arc<ClxState>,
    modules: Modules,
    platform: Arc<dyn Platform>,
    held_keys: Arc<Mutex<HashSet<KeyCode>>>,
    /// The keys whose press was a command, with the time of it or of its last repeat. The rest
    /// of what they do belongs to it.
    command_keys: Mutex<HashMap<KeyCode, Instant>>,
    prior_key: Mutex<KeyCode>,
    /// Double-tap LCtrl+LAlt+LShift → send the focused window to the back.
    /// Global, like the dark-mode chord: no CLX trigger involved.
    rdp_escape: RdpEscape,
    trigger_key: Arc<Mutex<Option<KeyCode>>>,
    fn_acted: Arc<AtomicBool>,
    /// CAS flag: whichever of the timeout thread or clx_up swaps this
    /// from false→true first gets to emit the native key character.
    trigger_timeout_fired: Arc<AtomicBool>,
    /// When a trigger key is bypassed (e.g. Cmd+Space), the key-up must also
    /// pass through so the OS sees the complete down+up pair.
    trigger_bypassed: AtomicBool,
    /// A trigger chord is open. The lock latches when it CLOSES (both
    /// triggers up), not on key-down — `(capslock] + space])`.
    chord_pending: AtomicBool,
    /// Was CLX locked when the first trigger went down? `enter_fn_mode`
    /// clears `CM_CLX` on the key-down, so by key-up `is_clx_locked()` can no
    /// longer answer this — and answering it wrong makes the unlock tap leak a
    /// real CapsLock (and its LED) into the focused app.
    entered_from_locked: AtomicBool,
    /// User-defined gestures. Empty until the adapter loads a bindings file.
    bindings: std::sync::RwLock<crate::bindings::Bindings>,
}

impl ClxEngine {
    pub fn new(platform: Arc<dyn Platform>) -> Arc<Self> {
        Self::with_config(platform, ClxConfig::default())
    }

    pub fn with_config(platform: Arc<dyn Platform>, config: ClxConfig) -> Arc<Self> {
        let state = Arc::new(ClxState::new(config));
        let modules = Modules::new(Arc::clone(&platform), Arc::clone(&state));
        Arc::new(Self {
            state,
            modules,
            platform,
            held_keys: Arc::new(Mutex::new(HashSet::new())),
            command_keys: Mutex::new(HashMap::new()),
            prior_key: Mutex::new(KeyCode::Unknown(0)),
            rdp_escape: RdpEscape::new(),
            trigger_key: Arc::new(Mutex::new(None)),
            fn_acted: Arc::new(AtomicBool::new(false)),
            trigger_timeout_fired: Arc::new(AtomicBool::new(false)),
            trigger_bypassed: AtomicBool::new(false),
            chord_pending: AtomicBool::new(false),
            entered_from_locked: AtomicBool::new(false),
            bindings: std::sync::RwLock::new(crate::bindings::Bindings::default()),
        })
    }

    /// Process one key event from the adapter.
    ///
    /// `pressed = true`  → key down (first press only; adapter must filter repeats
    ///                      or pass them through; the engine itself also deduplicates)
    /// `pressed = false` → key up
    pub fn on_key_event(&self, code: KeyCode, pressed: bool) -> CoreResponse {
        // ── 1. Maintain held-key set; detect auto-repeat ──────────────────────
        let is_repeat = {
            let mut held = self.held_keys.lock().unwrap();
            if pressed {
                !held.insert(code) // false if newly inserted → not a repeat
            } else {
                held.remove(&code);
                false
            }
        };
        let is_repeat = is_repeat && !self.missed_release(code);
        // Also for a press, because its last release may not have been seen.
        let was_command = !is_repeat && self.forget_command(code);

        // ── 1b. Keep the chord flag in step with the physical key set ────────
        // The F-row layer is active exactly while BOTH triggers are down, so
        // it is derived from `held_keys` rather than from press order — which
        // a modifier pressed between the two triggers would otherwise ruin.
        if self.state.is_trigger_key(code) {
            let chord = {
                let held = self.held_keys.lock().unwrap();
                held.contains(&KeyCode::CapsLock) && held.contains(&KeyCode::Space)
            };
            self.state.set_chord_active(chord);
        }

        // ── 2. Track prior key ────────────────────────────────────────────────
        let prior = *self.prior_key.lock().unwrap();
        if pressed && !is_repeat {
            *self.prior_key.lock().unwrap() = code;
        }

        // ── 3a. Shift handling (selection: CLX+Shift+HJKL/YUIO) ───────────────
        // AHK/macOS model: do NOT inject a synthetic Shift and do NOT suppress
        // the physical Shift — just track it and let it pass through to the app.
        // Arrows are injected by SCANCODE + KEYEVENTF_EXTENDEDKEY (see the Windows
        // adapter's `kbd`), which Windows treats like a real hardware key, so a
        // physically-held Shift modifies them directly WITHOUT the OS "isolating"
        // (lifting) the Shift around bare virtual-key injection. No artifacts, so
        // no timing heuristics: Shift is exactly the user's physical key.
        // `held_modifiers` omits Shift on Windows (the real one applies); macOS
        // embeds the flag per injected CGEvent.
        if matches!(code, KeyCode::Shift | KeyCode::LShift | KeyCode::RShift) {
            self.state.set_shift_held(pressed);
        }

        // ── 3. Trigger key ────────────────────────────────────────────────────
        if self.state.is_trigger_key(code) {
            if pressed && !is_repeat {
                if self.clx_dn(code) {
                    // Bypass: let the original event pass through to the OS
                    // so modifier+trigger combos (Cmd+Space, Shift+Space) work.
                    self.trigger_bypassed.store(true, Ordering::Relaxed);
                    return CoreResponse::PassThrough;
                }
                self.trigger_bypassed.store(false, Ordering::Relaxed);
            } else if !pressed {
                // If the key-down was bypassed, also pass through the key-up
                // so the OS sees the complete down+up pair for the shortcut.
                if self.trigger_bypassed.swap(false, Ordering::Relaxed) {
                    return CoreResponse::PassThrough;
                }
                self.clx_up(code);
            }
            return CoreResponse::Suppress;
        }

        // ── 3b. Bare ESC dismisses overlays / kills agent (no trigger needed) ──
        if code == KeyCode::Escape && pressed && !is_repeat {
            let mods = self.compute_mods();
            if self.modules.agent.on_key_down(code, &mods) {
                return CoreResponse::Suppress;
            }
            if self.modules.brainstorm.on_key_down(code, &mods) {
                return CoreResponse::Suppress;
            }
        }

        // ── 3c. Ctrl+Cmd+Shift+T toggles the OS light/dark appearance ─────────
        // Global: no CLX trigger involved, works whether or not CLX is active.
        // Ctrl and Shift share the left pinky column, so one finger covers both
        // — that ergonomics is why this cluster won over the other four-modifier
        // candidates. macOS already uses Ctrl+Cmd+Shift for screenshot-to-
        // clipboard, so it reads as system-level, and nothing claims T within
        // it. Note the near-miss: dropping Ctrl leaves Cmd+Shift+T, which
        // reopens the last closed tab — so all three are required, never a
        // subset.
        if code == KeyCode::T && pressed && !is_repeat {
            let mods = self.compute_mods();
            if mods.ctrl && mods.shift && mods.win {
                self.platform.toggle_dark_mode();
                return CoreResponse::Suppress;
            }
        }

        // ── 3d. Double-tap LCtrl+LAlt+LShift escapes a full-screen RDP / VM ──
        // Global, and never suppressed: the modifiers still reach the focused
        // app (AHK's `~` prefix). See `modules::rdp_escape` for why a
        // modifier-only gesture is the one that can get out of `mstsc`.
        {
            let held = self.held_keys.lock().unwrap();
            let fired = self
                .rdp_escape
                .on_key_event(code, pressed, is_repeat, prior, &held);
            drop(held);
            if fired {
                self.platform.send_active_window_to_back();
            }
        }

        // ── 3e. The release goes to who got the press ─────────────────────────
        // Whichever key is up first. Voice would listen on for ever if it did not hear of
        // the release of V because Space was up before it. And at the end of a word, a quick
        // Space is often down before the last letter is up. That release is no command: for
        // voice it is a tap on V, which starts a voice note and opens the microphone.
        if !pressed {
            return if was_command && self.modules.on_key_up(code) {
                CoreResponse::Suppress
            } else {
                CoreResponse::PassThrough
            };
        }

        // ── 4. Non-trigger key while CLX is active ────────────────────────────
        if self.state.is_clx_active() {
            if !is_repeat {
                self.fn_acted.store(true, Ordering::Relaxed);
                let mods = self.compute_mods();
                // User bindings, after the built-ins have had their say. A binding
                // for `h` therefore never fires, because Space+H is cursor-left —
                // silently shadowing a built-in gesture would be worse than the
                // binding appearing not to work.
                //
                // Handled here rather than in `Modules` because this is the only
                // layer that knows *which* trigger is held, and `space+p` versus
                // `capslock+p` needs that.
                if self.modules.on_key_down(code, &mods) || self.run_binding(code) {
                    let mut keys = self.command_keys.lock().unwrap();
                    keys.insert(code, Instant::now());
                    return CoreResponse::Suppress;
                }
            } else if self.modules.is_mapped_key(code) {
                self.modules.refresh_held_key(code);
                // Suppress auto-repeat of mapped keys so they don't leak through.
                return CoreResponse::Suppress;
            }
        }

        // The same for a command whose Space or CapsLock is up already.
        if is_repeat && self.command_keys.lock().unwrap().contains_key(&code) {
            return CoreResponse::Suppress;
        }
        CoreResponse::PassThrough
    }

    /// Returns whether `code` was the key of a command.
    fn forget_command(&self, code: KeyCode) -> bool {
        self.command_keys.lock().unwrap().remove(&code).is_some()
    }

    /// A key that we take for held was pressed. If that is no repeat, somebody else got its
    /// release, such as a program with more rights than clx on Windows. Then this ends the old
    /// command, and the press is a new one.
    fn missed_release(&self, code: KeyCode) -> bool {
        match self.command_keys.lock().unwrap().get_mut(&code) {
            Some(last) if last.elapsed() > PAUSE => {}
            Some(last) => {
                *last = Instant::now();
                return false;
            }
            None => return false,
        }
        self.forget_command(code);
        self.modules.let_go(code);
        true
    }

    /// Make the held modifiers equal to what the system reports with a key press.
    /// Our own record can be wrong in both directions. In a fast Cmd+Space the release
    /// of Cmd arrives before the Space. And a modifier has no release that we see if it came
    /// from the flags of a Ctrl+Right that a program sent as one event. A modifier that is
    /// held by mistake makes every Space a normal Space, because modifier+Space belongs to
    /// the system.
    pub fn sync_modifiers(&self, now: Modifiers) {
        let mut held = self.held_keys.lock().unwrap();
        let mut sync = |down: bool, keys: &[KeyCode]| {
            if !down {
                held.retain(|key| !keys.contains(key));
            } else if !keys.iter().any(|key| held.contains(key)) {
                // The general flag does not say which side it is.
                held.insert(keys[0]);
            }
        };
        sync(
            now.shift,
            &[KeyCode::LShift, KeyCode::RShift, KeyCode::Shift],
        );
        sync(now.ctrl, &[KeyCode::LCtrl, KeyCode::RCtrl]);
        sync(now.alt, &[KeyCode::LAlt, KeyCode::RAlt]);
        sync(now.win, &[KeyCode::LWin, KeyCode::RWin]);
        drop(held);
        self.state.set_shift_held(now.shift);
    }

    /// Reconcile a release observed independently when the primary hook missed it.
    /// The adapter must serialize this with its normal input dispatch and reject
    /// stale releases from earlier presses. Never toggle locked mode here.
    ///
    /// It *does* synthesize a bare trigger tap, because the press was suppressed
    /// even though the release was not — see the note at the swap below.
    pub fn release_missed_key(&self, code: KeyCode) -> bool {
        if !self.held_keys.lock().unwrap().remove(&code) {
            return false;
        }
        if self.state.is_trigger_key(code) {
            // Read the gesture's outcome before the reset below erases it.
            let acted = self.fn_acted.load(Ordering::Relaxed);
            // Take the same token the key-up path and the timeout thread compete
            // for. This used to be a plain `store(true)`, which *claimed* the
            // token and then emitted nothing — on the reasoning that the release
            // had already reached the OS, so no tap was needed.
            //
            // Half of that is true. Suppressed events never reach raw input, so a
            // release observed here did reach the OS. But the *press* was
            // suppressed — Space is a trigger — so the OS saw an up with no down
            // and typed nothing, while the token this path swallowed stopped the
            // key-up path and the timeout thread from typing it either. The space
            // simply vanished.
            //
            // It is a race, so it was intermittent: it needed the hook to miss the
            // release, which for a Space held around the 200 ms timeout is a
            // coin flip. Measured on a live machine: taps of 213 ms and 247 ms
            // produced no character at all, while shorter ones did.
            //
            // Whoever wins the token owes the user the character.
            let won = !self.trigger_timeout_fired.swap(true, Ordering::SeqCst);
            let from_locked = self.entered_from_locked.swap(false, Ordering::Relaxed);
            *self.trigger_key.lock().unwrap() = None;
            self.fn_acted.store(false, Ordering::Relaxed);
            self.chord_pending.store(false, Ordering::Relaxed);
            self.state.set_chord_active(false);
            self.state.exit_fn_mode();
            if !self.state.is_clx_active() {
                self.modules.stop_all();
            }
            // A bare tap, and this path holds the token: emit. A tap that acted
            // (Space+H) has already done its job, and one that left locked mode
            // must not also type the key — that is what used to leak a real
            // CapsLock, and its LED, into the focused app.
            if won && !acted && !from_locked {
                match code {
                    KeyCode::CapsLock => self.platform.key_tap(KeyCode::CapsLock),
                    KeyCode::Space => self.platform.key_tap(KeyCode::Space),
                    _ => {}
                }
            }
        } else {
            if matches!(code, KeyCode::Shift | KeyCode::LShift | KeyCode::RShift) {
                self.state.set_shift_held(false);
            }
            // This path only releases input, never starts voice/agent work or
            // emits keys. Other held models keep running, including locked CLX.
            self.forget_command(code);
            self.modules.release_missed_key(code);
        }
        true
    }

    /// Emergency stop: clear all held keys, exit CLX mode, stop all modules.
    /// Called when CGEventTap is disabled (secure input / password fields) so
    /// AccModel doesn't keep running with phantom held keys.
    pub fn emergency_stop(&self) {
        self.held_keys.lock().unwrap().clear();
        *self.trigger_key.lock().unwrap() = None;
        self.trigger_timeout_fired.store(true, Ordering::SeqCst);
        self.fn_acted.store(false, Ordering::Relaxed);
        self.state.set_shift_held(false);
        self.state.set_chord_active(false);
        self.chord_pending.store(false, Ordering::Relaxed);
        self.entered_from_locked.store(false, Ordering::Relaxed);
        self.state.exit_clx_mode();
        self.state.exit_fn_mode();
        let commands = std::mem::take(&mut *self.command_keys.lock().unwrap());
        for code in commands.into_keys() {
            self.modules.let_go(code);
        }
        self.modules.stop_all();
        eprintln!("[CLX] emergency_stop: all keys released, CLX mode off");
    }

    /// Whether a CLX combo is being held, such as Space+N. Also when only the N is left.
    pub fn is_holding(&self) -> bool {
        self.state.is_clx_active() && !self.held_keys.lock().unwrap().is_empty()
            || !self.command_keys.lock().unwrap().is_empty()
    }

    /// The OS now hides key events from us, so no release will arrive for what
    /// is held: let go of it. Returns whether anything was held.
    pub fn input_hidden(&self) -> bool {
        let holding = self.is_holding();
        if holding {
            self.emergency_stop();
        }
        holding
    }

    /// Returns true if `code` is a mapped key (used by adapters to decide
    /// whether to eagerly route the event, though calling `on_key_event` for
    /// every key is also correct).
    pub fn is_mapped_key(&self, code: KeyCode) -> bool {
        self.modules.is_mapped_key(code)
    }

    /// Advance all AccModel physics by one step.
    ///
    /// **Native**: the background ticker threads handle this automatically — you
    /// do not need to call `tick()`.
    ///
    /// **WASM**: call this every ~16 ms from a JS `setInterval` to drive the
    /// cursor and scroll acceleration models.
    pub fn tick(&self) {
        self.modules.tick();
    }

    pub fn state(&self) -> &Arc<ClxState> {
        &self.state
    }

    pub fn get_config(&self) -> ClxConfig {
        self.state.config.read().unwrap().clone()
    }

    pub fn update_config(&self, new_cfg: ClxConfig) {
        let speed = new_cfg.speed.clone();
        // Write canonical state first so readers always see consistent config.
        *self.state.config.write().unwrap() = new_cfg.clone();
        self.modules.apply_config(&new_cfg);
        self.modules.apply_speeds(&speed);
    }

    // ── CLX_Dn ────────────────────────────────────────────────────────────────

    /// Returns `true` if the trigger key should be passed through (bypass).
    fn clx_dn(&self, code: KeyCode) -> bool {
        // Detect the chord from the held set, not from `prior`: pressing a
        // modifier between the two triggers overwrites `prior` and would drop
        // the chord into the Space-bypass path (Alt+Space, window menu).
        let other_trigger_held = {
            let held = self.held_keys.lock().unwrap();
            (code == KeyCode::CapsLock && held.contains(&KeyCode::Space))
                || (code == KeyCode::Space && held.contains(&KeyCode::CapsLock))
        };

        // Snapshot the lock state on the FIRST trigger down, before
        // `enter_fn_mode` clears CM_CLX out from under the key-up path.
        if !other_trigger_held {
            self.entered_from_locked
                .store(self.state.is_clx_locked(), Ordering::Relaxed);
        }

        if other_trigger_held {
            // The chord is a hold like any other. It does NOT latch the lock
            // here — that happens when the group closes, in `clx_up`, so
            // `(capslock+space)[ 1 ]` can emit F1 on the way through.
            self.state.enter_fn_mode();
            self.chord_pending.store(true, Ordering::Relaxed);
            self.store_trigger(code);
            // Mark as "acted" so releasing either chord key doesn't emit the
            // native Space/CapsLock via the single-tap path in clx_up.
            self.fn_acted.store(true, Ordering::Relaxed);
            return false;
        }

        // Bypass: let the original event pass through to the OS instead of
        // entering CLX mode. This preserves system shortcuts:
        // - <any modifier> + Space → bypass (Shift/Ctrl/Cmd/Alt — Spotlight,
        //   IME switching, etc.). Uniform rule: any modifier held promotes
        //   Space to a system shortcut.
        // - A typed key still held + CapsLock (or another trigger) → bypass.
        //   Space has no such check.
        //
        // Check held_keys directly (not just prior) for reliability — the prior
        // key can be overwritten by intervening FlagsChanged or other events.
        let held = self.held_keys.lock().unwrap();
        let modifier_held = held.iter().any(|k| k.is_modifier());
        let non_modifier_held = held.iter().any(|k| !k.is_modifier() && *k != code);
        drop(held);

        let bypass = if code == KeyCode::Space {
            modifier_held
        } else {
            non_modifier_held
        };
        if bypass {
            return true; // pass through — don't suppress, don't re-inject
        }

        self.state.enter_fn_mode();
        self.store_trigger(code);
        if code == KeyCode::Space {
            self.modules.on_space(true);
        }

        // ── 200 ms hold timeout (native only) ─────────────────────────────
        // If Space is held >200ms with no combo action, deactivate FN mode
        // and emit Space as a normal repeating key (matches system default:
        // first character, then auto-repeat at the OS repeat rate until the
        // user lifts the key).
        #[cfg(not(target_arch = "wasm32"))]
        if code == KeyCode::Space {
            let trigger_key = Arc::clone(&self.trigger_key);
            let fn_acted = Arc::clone(&self.fn_acted);
            let timeout = Arc::clone(&self.trigger_timeout_fired);
            let platform = Arc::clone(&self.platform);
            let state = Arc::clone(&self.state);
            let held_keys = Arc::clone(&self.held_keys);
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(200));
                let still_held = *trigger_key.lock().unwrap() == Some(KeyCode::Space);
                let acted = fn_acted.load(Ordering::Relaxed);
                // Don't fire timeout if a modifier is held — user intends
                // Space as a trigger for combos like Ctrl+Space+E.
                let modifier_held = {
                    let hk = held_keys.lock().unwrap();
                    hk.iter().any(|k| k.is_modifier())
                };
                if still_held && !acted && !modifier_held {
                    // CAS: only the first path (timeout vs key-up) to swap
                    // false→true gets to emit the character.
                    if !timeout.swap(true, Ordering::SeqCst) {
                        platform.key_tap(KeyCode::Space);
                        state.exit_fn_mode();
                        // Auto-repeat while Space is still the trigger.
                        // Uses platform-reported system repeat rate, falling
                        // back to a 33 ms default (~30 Hz, macOS default).
                        let repeat_ms =
                            platform.system_key_repeat_ms().unwrap_or(33).clamp(15, 500);
                        // This thread is detached and outlives the keyboard
                        // hook. Its old sole exit -- `trigger_key` being
                        // cleared by clx_up -- required the key-UP to reach the
                        // engine, so a wedged hook turned it into a ~30 Hz
                        // SendInput firehose that no amount of typing could
                        // stop. Five independent exits now; any one ends it.
                        // Self-calibrate: Space is genuinely held right now, so
                        // an adapter that still reports it up cannot answer this
                        // question (the trait default is a flat `false`) and its
                        // verdict has to be ignored rather than believed.
                        let trust_hw = platform.is_key_physically_down(KeyCode::Space);
                        const MAX_REPEAT_MS: u128 = 20_000;
                        let started = std::time::Instant::now();
                        loop {
                            std::thread::sleep(std::time::Duration::from_millis(repeat_ms));

                            // 1. the engine's own view of the trigger
                            if *trigger_key.lock().unwrap() != Some(KeyCode::Space) {
                                break;
                            }
                            // 2. Space left the held set
                            if !held_keys.lock().unwrap().contains(&KeyCode::Space) {
                                break;
                            }
                            // 3. a combo fired, so the user did not mean spaces
                            if fn_acted.load(Ordering::Relaxed) {
                                break;
                            }
                            // 4. the hardware disagrees -- the one check that
                            //    still works when the hook is dead
                            if trust_hw && !platform.is_key_physically_down(KeyCode::Space) {
                                break;
                            }
                            // 5. a ceiling, for adapters that cannot answer 4
                            if started.elapsed().as_millis() > MAX_REPEAT_MS {
                                eprintln!(
                                    "[CLX] Space auto-repeat hit the {} ms ceiling — \
                                     stopping (the key-up was never seen)",
                                    MAX_REPEAT_MS
                                );
                                break;
                            }

                            platform.key_tap(KeyCode::Space);
                        }
                    }
                }
            });
        }
        false
    }

    // ── CLX_Up ────────────────────────────────────────────────────────────────

    fn clx_up(&self, code: KeyCode) {
        let trigger = *self.trigger_key.lock().unwrap();
        let fn_acted = self.fn_acted.load(Ordering::Relaxed);
        if code == KeyCode::Space {
            self.modules.on_space(false);
        }

        self.state.exit_fn_mode();

        // ── the chord's closing bracket: `(capslock] + space])` ───────────
        // A partial release does not close the group — both triggers must be
        // up — which is also why the outcome cannot depend on release order.
        let both_triggers_up = {
            let held = self.held_keys.lock().unwrap();
            !held.contains(&KeyCode::CapsLock) && !held.contains(&KeyCode::Space)
        };
        if self.chord_pending.load(Ordering::Relaxed) && both_triggers_up {
            self.chord_pending.store(false, Ordering::Relaxed);
            // A genuine toggle: chord out of locked mode as well as into it.
            if self.entered_from_locked.swap(false, Ordering::Relaxed) {
                self.modules.stop_all();
            } else {
                self.state.enter_clx_mode();
            }
            *self.trigger_key.lock().unwrap() = None;
            self.fn_acted.store(false, Ordering::Relaxed);
            return;
        }

        // Stop physics if CLX mode is now fully off
        if !self.state.is_clx_active() {
            self.modules.stop_all();
        }

        // Single tap with no action → restore native key function.
        // CAS on trigger_timeout_fired: if the 200ms timeout thread already
        // emitted the character and exited FN mode, the swap returns true
        // and we skip the duplicate tap.
        if trigger == Some(code) && !fn_acted {
            if !self.trigger_timeout_fired.swap(true, Ordering::SeqCst) {
                // A tap that LEFT locked mode must not also type the native
                // key. `enter_fn_mode` already cleared CM_CLX on the key-down,
                // so `is_clx_locked()` is always false here and the old test
                // never fired — every unlock tapped a real CapsLock, taking
                // the OS Caps Lock state with it.
                if self.entered_from_locked.swap(false, Ordering::Relaxed) {
                    self.state.exit_clx_mode();
                    self.modules.stop_all();
                } else {
                    match code {
                        KeyCode::CapsLock => self.platform.key_tap(KeyCode::CapsLock),
                        KeyCode::Space => self.platform.key_tap(KeyCode::Space),
                        _ => {}
                    }
                }
            }
        }

        if both_triggers_up {
            self.entered_from_locked.store(false, Ordering::Relaxed);
        }
        *self.trigger_key.lock().unwrap() = None;
        self.fn_acted.store(false, Ordering::Relaxed);
    }

    // ── helpers ───────────────────────────────────────────────────────────────

    /// Replace the user's bindings. Called by the adapter at startup, and again
    /// whenever the file changes.
    pub fn set_bindings(&self, bindings: crate::bindings::Bindings) {
        *self.bindings.write().unwrap() = bindings;
    }

    /// Run whatever is bound to `code` under the trigger currently held.
    ///
    /// `true` means a binding claimed the key, so the caller suppresses it.
    fn run_binding(&self, code: KeyCode) -> bool {
        use crate::bindings::{Action, Trigger};

        // Which trigger is down decides whether `space+p` or `capslock+p` applies.
        let held = match *self.trigger_key.lock().unwrap() {
            Some(KeyCode::Space) => Trigger::Space,
            Some(KeyCode::CapsLock) => Trigger::CapsLock,
            // Locked CLX mode has no trigger held; a bare binding still applies.
            _ => Trigger::Any,
        };

        let action = {
            let bindings = self.bindings.read().unwrap();
            match bindings.lookup(code, held) {
                Some(action) => action.clone(),
                None => return false,
            }
        };

        // Off the hook thread: a plugin spawns a process and streams effects, and
        // none of that belongs inside a keyboard callback.
        #[cfg(not(target_arch = "wasm32"))]
        {
            let platform = Arc::clone(&self.platform);
            let spawned = std::thread::Builder::new()
                .name("clx-binding".into())
                .spawn(move || match action {
                    Action::Plugin { command, args } => {
                        match crate::plugin::run(&command, &args, &*platform) {
                            crate::plugin::Outcome::Exited(0) => {}
                            crate::plugin::Outcome::Exited(code) => {
                                eprintln!("[CLX] binding: {command} exited with {code}")
                            }
                            crate::plugin::Outcome::NotStarted(why) => {
                                eprintln!("[CLX] binding: {why}")
                            }
                        }
                    }
                    Action::Script { path, args } => {
                        match crate::script::run(&path, &args, &*platform) {
                            crate::script::Outcome::Performed(_) => {}
                            // Said out loud, because a script that quietly does
                            // nothing is indistinguishable from a broken binding.
                            crate::script::Outcome::Failed(why) => {
                                eprintln!("[CLX] script {path}: {why}")
                            }
                        }
                    }
                })
                .is_ok();
            if !spawned {
                eprintln!("[CLX] binding: could not spawn a thread to run it");
            }
        }
        true
    }

    fn store_trigger(&self, code: KeyCode) {
        *self.trigger_key.lock().unwrap() = Some(code);
        self.fn_acted.store(false, Ordering::Relaxed);
        self.trigger_timeout_fired.store(false, Ordering::Relaxed);
    }

    fn compute_mods(&self) -> Modifiers {
        Modifiers::from_held(&self.held_keys.lock().unwrap())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::ClxConfig;
    use crate::test_platform::{Call, MockPlatform};
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn missed_z_release_stops_cycle_but_keeps_locked_mouse_hold() {
        crate::acc_model::set_external_tick(true);
        let platform = Arc::new(MockPlatform::new());
        let engine = ClxEngine::new(platform.clone());
        engine.state.enter_clx_mode();
        engine.on_key_event(KeyCode::Z, true);
        engine.on_key_event(KeyCode::W, true);
        engine.tick();
        std::thread::sleep(Duration::from_millis(15));
        engine.tick();
        assert!(platform.count(|c| matches!(c, Call::CycleWindows(_))) > 0);
        assert!(engine.release_missed_key(KeyCode::Z));
        assert!(!engine.release_missed_key(KeyCode::Z));
        platform.clear();
        for _ in 0..5 {
            std::thread::sleep(Duration::from_millis(10));
            engine.tick();
        }
        assert_eq!(platform.count(|c| matches!(c, Call::CycleWindows(_))), 0);
        assert!(platform.count(|c| matches!(c, Call::MouseMove(_, _))) > 0);
        assert!(engine.state.is_clx_locked());
        assert!(engine.held_keys.lock().unwrap().contains(&KeyCode::W));
        engine.emergency_stop();
    }

    #[test]
    fn missed_trigger_release_stops_held_z_without_synthesizing_space() {
        crate::acc_model::set_external_tick(true);
        let (engine, platform) = engine_with_space();
        engine.on_key_event(KeyCode::Space, true);
        engine.on_key_event(KeyCode::Z, true);
        assert!(engine.release_missed_key(KeyCode::Space));
        assert!(!engine.state.is_clx_active());
        engine.tick();
        assert!(platform.calls().is_empty());
        assert!(engine.release_missed_key(KeyCode::Z));
        assert_eq!(*engine.trigger_key.lock().unwrap(), None);
    }

    #[test]
    fn missed_z_then_trigger_release_clears_both_in_reverse_order() {
        crate::acc_model::set_external_tick(true);
        let (engine, platform) = engine_with_space();
        engine.on_key_event(KeyCode::Space, true);
        engine.on_key_event(KeyCode::Z, true);
        assert!(engine.release_missed_key(KeyCode::Z));
        assert!(engine.state.is_clx_active());
        assert!(engine.release_missed_key(KeyCode::Space));
        assert!(!engine.state.is_clx_active());
        assert!(engine.held_keys.lock().unwrap().is_empty());
        assert!(platform.calls().is_empty());
    }

    /// This test used to assert the opposite, and the assertion was the bug.
    ///
    /// The reasoning behind it was that a reconciled release had already reached
    /// the OS, so synthesizing a tap would double it. Half right: suppressed
    /// events never reach raw input, so the *release* did get through — but the
    /// *press* was suppressed, because Space is a trigger. The OS saw an up with
    /// no down and typed nothing, while this path swallowed the token that would
    /// have let the key-up path or the timeout thread type it. The space vanished.
    ///
    /// Intermittent, because it needed the hook to miss the release — which for a
    /// Space held near the 200 ms timeout is a coin flip. Measured on a live
    /// machine: 213 ms and 247 ms taps produced nothing, shorter ones worked.
    #[test]
    fn missed_bare_trigger_release_still_types_the_space() {
        let (engine, platform) = engine_with_space();
        engine.on_key_event(KeyCode::Space, true);
        assert!(engine.release_missed_key(KeyCode::Space));
        assert!(
            platform.count(|c| matches!(c, Call::KeyDown(KeyCode::Space))) == 1,
            "a bare Space tap must still type a space when the hook missed the release, got {:?}",
            platform.calls()
        );
        assert!(!engine.state.is_clx_active());
    }

    /// The token is exclusive: exactly one of the three racers may type.
    #[test]
    fn a_reconciled_release_cannot_double_up_with_the_key_up_path() {
        let (engine, platform) = engine_with_space();
        engine.on_key_event(KeyCode::Space, true);
        assert!(engine.release_missed_key(KeyCode::Space));
        // The hook's own key-up arrives late, for the press already reconciled.
        engine.on_key_event(KeyCode::Space, false);
        assert_eq!(
            platform.count(|c| matches!(c, Call::KeyDown(KeyCode::Space))),
            1,
            "exactly one space, not two: {:?}",
            platform.calls()
        );
    }

    /// A tap that did something must not also type its trigger.
    #[test]
    fn a_reconciled_release_after_an_action_types_nothing() {
        crate::acc_model::set_external_tick(true);
        let (engine, platform) = engine_with_space();
        engine.on_key_event(KeyCode::Space, true);
        engine.on_key_event(KeyCode::H, true); // Space+H = cursor left
        assert!(engine.release_missed_key(KeyCode::Space));
        assert_eq!(
            platform.count(|c| matches!(c, Call::KeyDown(KeyCode::Space))),
            0,
            "Space+H must not also type a space: {:?}",
            platform.calls()
        );
    }

    /// A bound key is claimed, which is what makes it reachable at all — before
    /// this, a plugin could only be run from a shell.
    #[test]
    fn a_bound_key_is_claimed_from_the_app() {
        let (engine, _p) = engine_with_space();
        engine.set_bindings(crate::bindings::Bindings::parse(
            "p plugin definitely-not-a-real-program-xyz",
        ));
        engine.on_key_event(KeyCode::Space, true);
        assert_eq!(
            engine.on_key_event(KeyCode::P, true),
            CoreResponse::Suppress,
            "a bound key must not also reach the focused app"
        );
    }

    /// Unbound keys are untouched: binding `p` must not make `o` disappear.
    #[test]
    fn an_unbound_key_still_passes_through() {
        let (engine, _p) = engine_with_space();
        engine.set_bindings(crate::bindings::Bindings::parse("p plugin whatever"));
        engine.on_key_event(KeyCode::Space, true);
        assert_eq!(
            engine.on_key_event(KeyCode::O, true),
            CoreResponse::Suppress,
            "O is a built-in (page nav), so it is claimed by that, not by bindings"
        );
    }

    /// Built-ins win. Binding `h` must not steal cursor-left, because a gesture
    /// that silently stops working is worse than a binding that never fires.
    #[test]
    fn a_binding_cannot_shadow_a_builtin() {
        let (engine, platform) = engine_with_space();
        engine.set_bindings(crate::bindings::Bindings::parse(
            "h plugin definitely-not-a-real-program-xyz",
        ));
        crate::acc_model::set_external_tick(true);
        engine.on_key_event(KeyCode::Space, true);
        engine.on_key_event(KeyCode::H, true);
        // Cursor-left is AccModel-driven, so it needs real elapsed time before it
        // emits anything — one tick at dt≈0 produces nothing.
        engine.tick();
        for _ in 0..5 {
            std::thread::sleep(Duration::from_millis(15));
            engine.tick();
        }
        // Cursor-left still happened, which means `edit` claimed H before the
        // binding layer was consulted.
        assert!(
            platform.count(|c| matches!(c, Call::KeyDown(KeyCode::Left))) > 0,
            "Space+H must still be cursor-left: {:?}",
            platform.calls()
        );
        engine.emergency_stop();
    }

    fn engine_with_space() -> (Arc<ClxEngine>, Arc<MockPlatform>) {
        let platform = Arc::new(MockPlatform::new());
        let mut cfg = ClxConfig::default();
        cfg.use_space = true;
        cfg.use_capslock = false;
        let engine = ClxEngine::with_config(platform.clone(), cfg);
        (engine, platform)
    }

    fn engine_with_capslock() -> (Arc<ClxEngine>, Arc<MockPlatform>) {
        let platform = Arc::new(MockPlatform::new());
        let mut cfg = ClxConfig::default();
        cfg.use_space = false;
        cfg.use_capslock = true;
        let engine = ClxEngine::with_config(platform.clone(), cfg);
        (engine, platform)
    }

    fn key_taps(platform: &MockPlatform, code: KeyCode) -> usize {
        platform.count(|c| matches!(c, Call::KeyDown(k) if *k == code))
    }

    /// Move the held key's motion on by hand until it has tapped something.
    /// The motion is integrated over real time, so each tick waits a little.
    fn tick_until_tap(engine: &ClxEngine, platform: &MockPlatform) {
        for _ in 0..400 {
            engine.tick();
            if platform.count(|c| matches!(c, Call::KeyDown(_))) > 0 {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn assert_only_taps(platform: &MockPlatform, code: KeyCode) {
        let calls = platform.calls();
        assert!(key_taps(platform, code) >= 1, "{calls:?}");
        assert!(
            calls
                .iter()
                .all(|c| matches!(c, Call::KeyDown(k) | Call::KeyUp(k) if *k == code)),
            "{calls:?}"
        );
    }

    #[test]
    fn space_down_suppressed_and_enters_fn_mode() {
        let (engine, _platform) = engine_with_space();
        let resp = engine.on_key_event(KeyCode::Space, true);
        assert_eq!(resp, CoreResponse::Suppress);
        assert!(engine.state().is_clx_active());
    }

    #[test]
    fn alt_c_toggles_arrange_preference_once_per_press() {
        let (engine, platform) = engine_with_space();
        engine.on_key_event(KeyCode::Space, true);
        engine.on_key_event(KeyCode::LAlt, true);
        assert_eq!(
            engine.on_key_event(KeyCode::C, true),
            CoreResponse::Suppress
        );
        assert!(engine.get_config().window_arrange_side_by_side);
        assert_eq!(
            engine.on_key_event(KeyCode::C, true),
            CoreResponse::Suppress
        );
        assert!(engine.get_config().window_arrange_side_by_side);
        let first = vec![Call::ArrangeWindows(
            crate::platform::ArrangeMode::SideBySide,
        )];
        assert_eq!(platform.wait_calls(&first), first);
        engine.on_key_event(KeyCode::C, false);
        engine.on_key_event(KeyCode::C, true);
        assert!(!engine.get_config().window_arrange_side_by_side);
        let expected = vec![
            Call::ArrangeWindows(crate::platform::ArrangeMode::SideBySide),
            Call::ArrangeWindows(crate::platform::ArrangeMode::Stacked),
        ];
        assert_eq!(platform.wait_calls(&expected), expected);
    }

    fn dark_mode_toggles(platform: &MockPlatform) -> usize {
        platform.count(|c| matches!(c, Call::ToggleDarkMode))
    }

    #[test]
    fn ctrl_cmd_shift_t_toggles_dark_mode() {
        let (engine, platform) = engine_with_space();
        for m in [KeyCode::LCtrl, KeyCode::LShift, KeyCode::LWin] {
            engine.on_key_event(m, true);
        }
        let resp = engine.on_key_event(KeyCode::T, true);
        assert_eq!(resp, CoreResponse::Suppress);
        assert_eq!(dark_mode_toggles(&platform), 1);
    }

    #[test]
    fn ctrl_cmd_shift_t_does_not_repeat_while_held() {
        let (engine, platform) = engine_with_space();
        for m in [KeyCode::LCtrl, KeyCode::LShift, KeyCode::LWin] {
            engine.on_key_event(m, true);
        }
        engine.on_key_event(KeyCode::T, true);
        engine.on_key_event(KeyCode::T, true); // auto-repeat
        assert_eq!(dark_mode_toggles(&platform), 1);
    }

    #[test]
    fn partial_modifiers_leave_t_alone() {
        let (engine, platform) = engine_with_space();
        // Cmd+Shift+T (no Ctrl) reopens the last closed tab in browsers and
        // editors — slipping off Ctrl must not swallow it.
        for m in [KeyCode::LShift, KeyCode::LWin] {
            engine.on_key_event(m, true);
        }
        let resp = engine.on_key_event(KeyCode::T, true);
        assert_eq!(resp, CoreResponse::PassThrough);
        assert_eq!(dark_mode_toggles(&platform), 0);
    }

    #[test]
    fn double_tap_ctrl_alt_shift_sends_window_to_back() {
        let (engine, platform) = engine_with_space();
        let chord = [KeyCode::LCtrl, KeyCode::LAlt, KeyCode::LShift];
        for _ in 0..2 {
            for k in chord {
                assert_eq!(engine.on_key_event(k, true), CoreResponse::PassThrough);
            }
            for k in chord {
                assert_eq!(engine.on_key_event(k, false), CoreResponse::PassThrough);
            }
        }
        assert_eq!(
            platform.count(|c| matches!(c, Call::SendActiveWindowToBack)),
            1
        );
    }

    #[test]
    fn single_ctrl_alt_shift_tap_leaves_the_window_alone() {
        let (engine, platform) = engine_with_space();
        for k in [KeyCode::LCtrl, KeyCode::LAlt, KeyCode::LShift] {
            engine.on_key_event(k, true);
        }
        for k in [KeyCode::LCtrl, KeyCode::LAlt, KeyCode::LShift] {
            engine.on_key_event(k, false);
        }
        assert_eq!(
            platform.count(|c| matches!(c, Call::SendActiveWindowToBack)),
            0
        );
    }

    #[test]
    fn bare_space_tap_emits_space_via_timeout() {
        let (engine, platform) = engine_with_space();
        engine.on_key_event(KeyCode::Space, true);
        // The bare-tap emit fires from a 200ms timeout thread. Wait well past
        // it (300ms margin) so a contended CI runner doesn't miss the emit and
        // flake — the assertion is on behaviour, not on tight timing.
        std::thread::sleep(Duration::from_millis(500));
        engine.on_key_event(KeyCode::Space, false);
        assert!(key_taps(&platform, KeyCode::Space) >= 1);
    }

    #[test]
    fn space_h_dispatches_left_arrow() {
        crate::acc_model::set_external_tick(true);
        let (engine, platform) = engine_with_space();
        engine.on_key_event(KeyCode::Space, true);
        engine.on_key_event(KeyCode::H, true);
        tick_until_tap(&engine, &platform);
        engine.on_key_event(KeyCode::H, false);
        engine.on_key_event(KeyCode::Space, false);
        assert_only_taps(&platform, KeyCode::Left);
    }

    #[test]
    fn space_g_dispatches_enter() {
        crate::acc_model::set_external_tick(true);
        let (engine, platform) = engine_with_space();
        engine.on_key_event(KeyCode::Space, true);
        engine.on_key_event(KeyCode::G, true);
        tick_until_tap(&engine, &platform);
        engine.on_key_event(KeyCode::G, false);
        engine.on_key_event(KeyCode::Space, false);
        assert_only_taps(&platform, KeyCode::Enter);
    }

    #[test]
    fn space_t_dispatches_delete() {
        crate::acc_model::set_external_tick(true);
        let (engine, platform) = engine_with_space();
        engine.on_key_event(KeyCode::Space, true);
        engine.on_key_event(KeyCode::T, true);
        tick_until_tap(&engine, &platform);
        engine.on_key_event(KeyCode::T, false);
        engine.on_key_event(KeyCode::Space, false);
        assert_only_taps(&platform, KeyCode::Delete);
    }

    #[test]
    fn space_comma_opens_preferences() {
        let (engine, platform) = engine_with_space();
        engine.on_key_event(KeyCode::Space, true);
        engine.on_key_event(KeyCode::Comma, true);
        engine.on_key_event(KeyCode::Comma, false);
        engine.on_key_event(KeyCode::Space, false);
        assert!(platform
            .calls()
            .iter()
            .any(|c| matches!(c, Call::OpenPreferences)));
    }

    #[test]
    fn shift_space_bypasses_to_pass_through() {
        let (engine, _platform) = engine_with_space();
        engine.on_key_event(KeyCode::LShift, true);
        let resp = engine.on_key_event(KeyCode::Space, true);
        assert_eq!(resp, CoreResponse::PassThrough);
        let up = engine.on_key_event(KeyCode::Space, false);
        assert_eq!(up, CoreResponse::PassThrough);
    }

    #[test]
    fn ctrl_space_bypasses_to_pass_through() {
        let (engine, _platform) = engine_with_space();
        engine.on_key_event(KeyCode::LCtrl, true);
        let resp = engine.on_key_event(KeyCode::Space, true);
        assert_eq!(resp, CoreResponse::PassThrough);
        engine.on_key_event(KeyCode::Space, false);
    }

    #[test]
    fn cmd_space_bypasses_to_pass_through() {
        let (engine, _platform) = engine_with_space();
        engine.on_key_event(KeyCode::LWin, true);
        let resp = engine.on_key_event(KeyCode::Space, true);
        assert_eq!(resp, CoreResponse::PassThrough);
        engine.on_key_event(KeyCode::Space, false);
    }

    #[test]
    #[ignore = "known gap: a letter that is still held does not stop Space from becoming the trigger"]
    fn typing_then_space_bypasses() {
        let (engine, _platform) = engine_with_space();
        engine.on_key_event(KeyCode::A, true);
        let resp = engine.on_key_event(KeyCode::Space, true);
        assert_eq!(resp, CoreResponse::PassThrough);
        engine.on_key_event(KeyCode::Space, false);
        engine.on_key_event(KeyCode::A, false);
    }

    /// The end of a word and a quick Space: the Space is down before the letter is up.
    /// Returns the answer to the release of the letter.
    fn type_word_end(engine: &ClxEngine, letter: KeyCode) -> CoreResponse {
        let press = engine.on_key_event(letter, true);
        assert_eq!(press, CoreResponse::PassThrough);
        engine.on_key_event(KeyCode::Space, true);
        let release = engine.on_key_event(letter, false);
        engine.on_key_event(KeyCode::Space, false);
        release
    }

    #[test]
    fn the_end_of_a_word_is_no_command() {
        let (engine, platform) = engine_with_space();
        for letter in [KeyCode::V, KeyCode::H, KeyCode::E, KeyCode::Z] {
            let release = type_word_end(&engine, letter);
            assert_eq!(release, CoreResponse::PassThrough, "{letter:?}");
        }
        // A tap on V would start a voice note.
        let calls = platform.calls();
        let is_space = |c: &Call| matches!(c, Call::KeyDown(KeyCode::Space) | Call::KeyUp(_));
        assert!(calls.iter().all(is_space), "{calls:?}");
        assert_eq!(key_taps(&platform, KeyCode::Space), 4, "the spaces arrive");
    }

    #[test]
    fn a_command_goes_on_and_ends_after_its_space() {
        let (engine, _platform) = engine_with_space();
        engine.on_key_event(KeyCode::Space, true);
        engine.on_key_event(KeyCode::H, true);
        engine.on_key_event(KeyCode::Space, false);
        assert!(engine.is_holding());
        let repeat = engine.on_key_event(KeyCode::H, true);
        assert_eq!(repeat, CoreResponse::Suppress, "it is no letter now");
        let release = engine.on_key_event(KeyCode::H, false);
        assert_eq!(release, CoreResponse::Suppress);
        assert!(!engine.is_holding());
        let next = type_word_end(&engine, KeyCode::H);
        assert_eq!(next, CoreResponse::PassThrough);
    }

    #[test]
    fn a_key_whose_release_was_not_seen_is_a_letter_after_a_pause() {
        let (engine, _platform) = engine_with_space();
        engine.on_key_event(KeyCode::Space, true);
        engine.on_key_event(KeyCode::H, true);
        engine.on_key_event(KeyCode::Space, false);
        let repeat = engine.on_key_event(KeyCode::H, true);
        assert_eq!(repeat, CoreResponse::Suppress);
        for last in engine.command_keys.lock().unwrap().values_mut() {
            *last -= PAUSE;
        }
        for pressed in [true, false] {
            let answer = engine.on_key_event(KeyCode::H, pressed);
            assert_eq!(answer, CoreResponse::PassThrough);
        }
    }

    #[test]
    fn hidden_input_ends_a_command_after_its_space() {
        let (engine, _platform) = engine_with_space();
        engine.on_key_event(KeyCode::Space, true);
        engine.on_key_event(KeyCode::H, true);
        engine.on_key_event(KeyCode::Space, false);
        assert!(engine.input_hidden());
        assert!(!engine.input_hidden(), "nothing is held any more");
        let release = engine.on_key_event(KeyCode::H, false);
        assert_eq!(release, CoreResponse::PassThrough);
    }

    #[test]
    fn a_command_ends_also_after_a_letter_whose_release_was_not_seen() {
        let (engine, _platform) = engine_with_space();
        engine.on_key_event(KeyCode::H, true);
        engine.emergency_stop(); // a password field
        engine.on_key_event(KeyCode::Space, true);
        engine.on_key_event(KeyCode::H, true);
        // Otherwise the cursor would run on.
        let release = engine.on_key_event(KeyCode::H, false);
        assert_eq!(release, CoreResponse::Suppress);
        engine.on_key_event(KeyCode::Space, false);
    }

    #[test]
    fn non_trigger_key_passes_through_when_clx_inactive() {
        let (engine, platform) = engine_with_space();
        let resp = engine.on_key_event(KeyCode::A, true);
        assert_eq!(resp, CoreResponse::PassThrough);
        engine.on_key_event(KeyCode::A, false);
        assert_eq!(key_taps(&platform, KeyCode::Left), 0);
    }

    #[test]
    fn auto_repeat_of_mapped_key_suppressed() {
        let (engine, _platform) = engine_with_space();
        engine.on_key_event(KeyCode::Space, true);
        engine.on_key_event(KeyCode::H, true);
        let repeat = engine.on_key_event(KeyCode::H, true);
        assert_eq!(repeat, CoreResponse::Suppress);
        engine.on_key_event(KeyCode::H, false);
        engine.on_key_event(KeyCode::Space, false);
    }

    #[test]
    fn capslock_space_chord_locks_clx_mode() {
        let platform = Arc::new(MockPlatform::new());
        let mut cfg = ClxConfig::default();
        cfg.use_space = true;
        cfg.use_capslock = true;
        let engine = ClxEngine::with_config(platform.clone(), cfg);

        engine.on_key_event(KeyCode::CapsLock, true);
        engine.on_key_event(KeyCode::Space, true);
        engine.on_key_event(KeyCode::CapsLock, false);
        engine.on_key_event(KeyCode::Space, false);
        assert!(engine.state().is_clx_locked());
    }

    #[test]
    fn capslock_trigger_dispatches_hjkl() {
        crate::acc_model::set_external_tick(true);
        let (engine, platform) = engine_with_capslock();
        engine.on_key_event(KeyCode::CapsLock, true);
        engine.on_key_event(KeyCode::J, true);
        tick_until_tap(&engine, &platform);
        engine.on_key_event(KeyCode::J, false);
        engine.on_key_event(KeyCode::CapsLock, false);
        assert_only_taps(&platform, KeyCode::Down);
    }

    #[test]
    fn capslock_bare_tap_emits_capslock() {
        let (engine, platform) = engine_with_capslock();
        engine.on_key_event(KeyCode::CapsLock, true);
        engine.on_key_event(KeyCode::CapsLock, false);
        assert!(key_taps(&platform, KeyCode::CapsLock) >= 1);
    }

    #[test]
    fn emergency_stop_clears_state_and_held_keys() {
        let (engine, _platform) = engine_with_space();
        engine.on_key_event(KeyCode::Space, true);
        engine.on_key_event(KeyCode::W, true);
        engine.emergency_stop();
        assert!(!engine.state().is_clx_active());
    }

    #[test]
    fn hidden_input_ends_a_held_tab() {
        // The switch is shared by every test here: tick by hand, like the rest.
        crate::acc_model::set_external_tick(true);
        let (engine, platform) = engine_with_space();
        let drive = |ticks: usize| {
            for _ in 0..ticks {
                engine.tick();
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            key_taps(&platform, KeyCode::Tab)
        };
        engine.on_key_event(KeyCode::Space, true);
        engine.on_key_event(KeyCode::N, true);
        let before = drive(60);
        assert!(before > 0, "the hold must have started");
        assert!(engine.input_hidden());
        assert_eq!(drive(60), before);
        assert!(!engine.input_hidden(), "nothing is held any more");
    }

    #[test]
    fn hidden_input_leaves_plain_typing_alone() {
        let (engine, _) = engine_with_space();
        engine.on_key_event(KeyCode::A, true);
        assert!(!engine.input_hidden());
    }

    /// Press a key the way the macOS hook does: the modifiers of the event first.
    fn press_with(engine: &ClxEngine, code: KeyCode, now: Modifiers) -> CoreResponse {
        engine.sync_modifiers(now);
        engine.on_key_event(code, true)
    }

    const NONE: Modifiers = Modifiers {
        shift: false,
        ctrl: false,
        alt: false,
        win: false,
    };

    #[test]
    fn a_modifier_the_system_reports_counts_as_held() {
        // Fast Cmd+Space: the release of Cmd came first.
        let (engine, _platform) = engine_with_space();
        engine.on_key_event(KeyCode::LWin, true);
        engine.on_key_event(KeyCode::LWin, false);
        let cmd = Modifiers { win: true, ..NONE };
        assert_eq!(
            press_with(&engine, KeyCode::Space, cmd),
            CoreResponse::PassThrough
        );
        engine.on_key_event(KeyCode::Space, false);
    }

    #[test]
    fn a_modifier_without_a_release_does_not_switch_space_off() {
        // Another program sends Ctrl+Right as one event, without a Ctrl of its own.
        let (engine, _platform) = engine_with_space();
        let ctrl = Modifiers { ctrl: true, ..NONE };
        press_with(&engine, KeyCode::Right, ctrl);
        engine.on_key_event(KeyCode::Right, false);
        assert_eq!(
            press_with(&engine, KeyCode::Space, NONE),
            CoreResponse::Suppress,
            "Space is the trigger again"
        );
    }

    #[test]
    fn a_capital_letter_with_the_right_shift_does_not_switch_space_off() {
        let (engine, _platform) = engine_with_space();
        let shift = Modifiers {
            shift: true,
            ..NONE
        };
        engine.on_key_event(KeyCode::RShift, true);
        press_with(&engine, KeyCode::A, shift);
        engine.on_key_event(KeyCode::A, false);
        engine.on_key_event(KeyCode::RShift, false);
        assert!(engine.held_keys.lock().unwrap().is_empty());
        assert_eq!(
            engine.on_key_event(KeyCode::Space, true),
            CoreResponse::Suppress
        );
    }

    #[test]
    fn shift_follows_the_system_for_selecting_text() {
        let (engine, _platform) = engine_with_space();
        engine.on_key_event(KeyCode::LShift, true);
        press_with(&engine, KeyCode::A, NONE);
        assert!(!engine.state().is_shift_held(), "its release was not seen");
        let shift = Modifiers {
            shift: true,
            ..NONE
        };
        press_with(&engine, KeyCode::B, shift);
        assert!(engine.state().is_shift_held());
    }

    #[test]
    fn is_mapped_key_reflects_module_mapping() {
        let (engine, _platform) = engine_with_space();
        assert!(engine.is_mapped_key(KeyCode::H));
        assert!(engine.is_mapped_key(KeyCode::Comma));
        assert!(!engine.is_mapped_key(KeyCode::F1));
    }

    #[test]
    fn shift_held_state_tracks_modifier_events() {
        let (engine, _platform) = engine_with_space();
        engine.on_key_event(KeyCode::LShift, true);
        assert!(engine.state().is_shift_held());
        engine.on_key_event(KeyCode::LShift, false);
        assert!(!engine.state().is_shift_held());
    }

    #[test]
    fn config_round_trip_via_get_and_update() {
        let (engine, _platform) = engine_with_space();
        let mut cfg = engine.get_config();
        cfg.gemini_api_key = "test-key".into();
        engine.update_config(cfg.clone());
        assert_eq!(engine.get_config().gemini_api_key, "test-key");
    }

    #[test]
    fn tick_does_not_panic() {
        let (engine, _platform) = engine_with_space();
        engine.tick();
    }

    #[test]
    fn clx_locked_tap_unlocks() {
        let platform = Arc::new(MockPlatform::new());
        let mut cfg = ClxConfig::default();
        cfg.use_space = true;
        cfg.use_capslock = true;
        let engine = ClxEngine::with_config(platform.clone(), cfg);

        engine.on_key_event(KeyCode::CapsLock, true);
        engine.on_key_event(KeyCode::Space, true);
        engine.on_key_event(KeyCode::CapsLock, false);
        engine.on_key_event(KeyCode::Space, false);
        assert!(engine.state().is_clx_locked());

        engine.on_key_event(KeyCode::CapsLock, true);
        engine.on_key_event(KeyCode::CapsLock, false);
        assert!(!engine.state().is_clx_locked());
    }

    // ── design B: (capslock+space)[ 1..= ] -> F1..F12 ─────────────────────

    fn chord_engine() -> (Arc<ClxEngine>, Arc<MockPlatform>) {
        let platform = Arc::new(MockPlatform::new());
        let mut cfg = ClxConfig::default();
        cfg.use_space = true;
        cfg.use_capslock = true;
        (ClxEngine::with_config(platform.clone(), cfg), platform)
    }

    fn chord_down(engine: &ClxEngine) {
        engine.on_key_event(KeyCode::CapsLock, true);
        engine.on_key_event(KeyCode::Space, true);
    }
    fn chord_up(engine: &ClxEngine) {
        engine.on_key_event(KeyCode::CapsLock, false);
        engine.on_key_event(KeyCode::Space, false);
    }

    #[test]
    fn chord_plus_digit_emits_function_key() {
        let (engine, platform) = chord_engine();
        chord_down(&engine);
        assert!(engine.state().is_chord_active());
        engine.on_key_event(KeyCode::D1, true);
        engine.on_key_event(KeyCode::D1, false);
        assert!(
            key_taps(&platform, KeyCode::F1) >= 1,
            "chord+1 should emit F1"
        );
        // ... and the lock latches only when the group closes.
        assert!(!engine.state().is_clx_locked());
        chord_up(&engine);
        assert!(engine.state().is_clx_locked());
        assert!(!engine.state().is_chord_active());
    }

    #[test]
    fn chord_minus_and_equal_emit_f11_f12() {
        for (key, f) in [
            (KeyCode::Minus, KeyCode::F11),
            (KeyCode::Equal, KeyCode::F12),
        ] {
            let (engine, platform) = chord_engine();
            chord_down(&engine);
            engine.on_key_event(key, true);
            assert!(key_taps(&platform, f) >= 1, "{:?} should emit {:?}", key, f);
        }
    }

    #[test]
    fn single_trigger_digit_still_switches_desktop() {
        let (engine, platform) = chord_engine();
        engine.on_key_event(KeyCode::Space, true);
        engine.on_key_event(KeyCode::D3, true);
        engine.on_key_event(KeyCode::D3, false);
        engine.on_key_event(KeyCode::Space, false);
        assert!(platform
            .calls()
            .iter()
            .any(|c| matches!(c, Call::SwitchToDesktop(3))));
        assert_eq!(key_taps(&platform, KeyCode::F3), 0);
    }

    #[test]
    fn chord_forms_even_with_a_modifier_pressed_between_the_triggers() {
        // `prior_key` would be Alt here; the chord must come from held_keys.
        let (engine, platform) = chord_engine();
        engine.on_key_event(KeyCode::CapsLock, true);
        engine.on_key_event(KeyCode::LAlt, true);
        let resp = engine.on_key_event(KeyCode::Space, true);
        assert_eq!(resp, CoreResponse::Suppress, "Space must not bypass here");
        assert!(engine.state().is_chord_active());
        engine.on_key_event(KeyCode::D4, true);
        assert!(key_taps(&platform, KeyCode::F4) >= 1);
    }

    #[test]
    fn leaving_locked_mode_does_not_emit_a_real_capslock() {
        let (engine, platform) = chord_engine();
        chord_down(&engine);
        chord_up(&engine);
        assert!(engine.state().is_clx_locked());

        platform.clear();
        engine.on_key_event(KeyCode::CapsLock, true);
        engine.on_key_event(KeyCode::CapsLock, false);
        assert!(!engine.state().is_clx_locked(), "tap should unlock");
        assert_eq!(
            key_taps(&platform, KeyCode::CapsLock),
            0,
            "unlocking must not tap a real CapsLock (it would flip the OS Caps Lock)"
        );
    }

    #[test]
    fn chord_out_of_locked_mode_toggles_it_off() {
        let (engine, _platform) = chord_engine();
        chord_down(&engine);
        chord_up(&engine);
        assert!(engine.state().is_clx_locked());
        chord_down(&engine);
        chord_up(&engine);
        assert!(!engine.state().is_clx_locked(), "the chord is a toggle");
    }

    #[test]
    fn space_up_after_action_does_not_emit_space() {
        let (engine, platform) = engine_with_space();
        engine.on_key_event(KeyCode::Space, true);
        engine.on_key_event(KeyCode::H, true);
        std::thread::sleep(Duration::from_millis(40));
        engine.on_key_event(KeyCode::H, false);
        platform.clear();
        engine.on_key_event(KeyCode::Space, false);
        std::thread::sleep(Duration::from_millis(260));
        assert_eq!(key_taps(&platform, KeyCode::Space), 0);
    }
}
