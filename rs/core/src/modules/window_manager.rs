use crate::acc_model::AccModel2D;
use crate::key_code::{KeyCode, Modifiers};
use crate::platform::{ArrangeMode, Platform};
use crate::state::{ClxState, SpeedConfig};
/// CLX-WindowManager – window cycling (AccModel), tiling, close/kill.
///
/// Z uses AccModel2D for accelerating window cycling — hold Z to cycle
/// faster and faster, like HJKL cursor movement.
use std::sync::Arc;

pub struct WindowManagerModule {
    platform: Arc<dyn Platform>,
    cycle: AccModel2D,
    state: Arc<ClxState>,
}

impl WindowManagerModule {
    pub fn new(platform: Arc<dyn Platform>, state: Arc<ClxState>) -> Self {
        let speed = state
            .config
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .speed
            .clone();
        let p = Arc::clone(&platform);
        let cycle = AccModel2D::new(
            Arc::new(move |dx, _dy, phase| {
                if phase == "MOVE" {
                    // dx > 0 = forward, dx < 0 = backward
                    for _ in 0..dx.abs() {
                        p.cycle_windows(if dx > 0 { 1 } else { -1 });
                    }
                }
            }),
            speed.cursor_speed * 0.5, // slower than cursor — windows are heavier
            speed.cursor_speed * 0.5,
            250.0,
        );
        // Reviewer-requested last resort if both hook and raw releases are
        // unavailable. Z repeats extend this deadline without changing physics.
        cycle.set_max_active(std::time::Duration::from_secs(2));
        // The guarantee against the cycling flood. The time ceiling above bounds
        // how *long* a runaway lasts, which is the wrong currency here: two
        // seconds of cycling at full speed is hundreds of window switches, and
        // that is what the user experiences as endless. So cap the *count* of
        // switches a gesture may make without a typematic repeat to refill the
        // budget. A held Z refills it continuously and cycles as far as ever; a Z
        // whose key-up was eaten by the window we just cycled into gets eight
        // switches, not hundreds.
        //
        // This is the layer that does not need to know *why* the key-up went
        // missing. Every previous fix named the culprit — elevated windows, DWM
        // ghosts, hung apps, full-screen RDP, and then Magnifier — and the list
        // kept growing. Skipping those windows (see `window_is_unreachable`)
        // stops us landing there; this stops the next unknown one from mattering.
        cycle.set_max_steps(8);
        // Cycling can carry us into a session that eats the keyboard — a
        // full-screen RDP is the case that bit us: stepping to the next virtual
        // desktop hands focus back to whatever lived there, and if that is
        // mstsc every following keystroke, including Z's key-up, goes to the
        // remote machine. The model would then cycle desktops forever.
        //
        // Arriving is not the error — that is where the user was going. So the
        // gesture simply ends there, checked once per tick because the desktop
        // switch is asynchronous and we only learn where we landed afterwards.
        //
        // (The `key_watchdog` that used to occupy this slot is gone for good:
        // it asked `GetAsyncKeyState` about keys the hook had already
        // suppressed, which that API cannot see.)
        let wd_platform = Arc::clone(&platform);
        cycle.set_watchdog(Arc::new(move || !wd_platform.foreground_captures_input()));

        Self {
            platform,
            cycle,
            state,
        }
    }

    pub fn apply_speeds(&self, s: &SpeedConfig) {
        self.cycle
            .set_ratios(s.cursor_speed * 0.5, s.cursor_speed * 0.5, 250.0);
    }

    pub fn stop(&self) {
        self.cycle.stop();
    }

    pub fn tick(&self) {
        self.cycle.tick_once();
    }

    pub fn refresh_held_key(&self, key: KeyCode) {
        if key == KeyCode::Z {
            // Z owns both directions; refresh only the one already held.
            self.cycle.refresh_direction(0);
            self.cycle.refresh_direction(1);
        }
    }

    pub fn on_key_down(&self, key: KeyCode, mods: &Modifiers) -> bool {
        match key {
            KeyCode::Z => {
                if mods.shift {
                    self.cycle.press_left()
                }
                // backward
                else {
                    self.cycle.press_right()
                } // forward
                true
            }
            KeyCode::X => {
                // Off-thread: close/kill can call out to AX/AppleScript and
                // block hundreds of ms — keep the event-tap callback fast so
                // the OS doesn't disable the tap.
                let p = Arc::clone(&self.platform);
                let ctrl_alt = mods.ctrl && mods.alt;
                let shift = mods.shift;
                std::thread::spawn(move || {
                    if ctrl_alt {
                        p.kill_window()
                    } else if shift {
                        p.close_window()
                    } else {
                        p.close_tab()
                    }
                });
                true
            }
            KeyCode::C => {
                if mods.alt {
                    {
                        let mut cfg = self.state.config.write().unwrap_or_else(|e| e.into_inner());
                        cfg.window_arrange_side_by_side = !cfg.window_arrange_side_by_side;
                    }
                    self.platform.arrange_preference_changed();
                }
                // arrange_windows iterates AX windows + animates resize — was
                // taking 1.5–2s synchronously and tripping the CGEventTap
                // 1s timeout, which fires emergency_stop and drops Space.
                let p = Arc::clone(&self.platform);
                let side_by_side = self
                    .state
                    .config
                    .read()
                    .unwrap()
                    .window_arrange_side_by_side;
                // Alt+C applies the new default once; Shift only inverts a
                // regular arrange request, not the default-mode toggle.
                let mode = if (mods.shift && !mods.alt) ^ side_by_side {
                    ArrangeMode::SideBySide
                } else {
                    ArrangeMode::Stacked
                };
                std::thread::spawn(move || p.arrange_windows(mode));
                true
            }
            KeyCode::Period => {
                let p = Arc::clone(&self.platform);
                std::thread::spawn(move || p.restart());
                true
            }
            _ => false,
        }
    }

    pub fn on_key_up(&self, key: KeyCode) -> bool {
        match key {
            KeyCode::Z => {
                self.cycle.stop();
                true
            }
            _ => false,
        }
    }

    pub fn is_mapped_key(&self, key: KeyCode) -> bool {
        matches!(key, KeyCode::Z | KeyCode::X | KeyCode::C | KeyCode::Period)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::ClxConfig;
    use crate::test_platform::{Call, MockPlatform};

    fn setup() -> (Arc<MockPlatform>, WindowManagerModule) {
        let mock = Arc::new(MockPlatform::new());
        let state = Arc::new(ClxState::new(ClxConfig::default()));
        let module = WindowManagerModule::new(mock.clone(), state);
        (mock, module)
    }

    fn mods(shift: bool, ctrl: bool, alt: bool) -> Modifiers {
        let mut m = Modifiers::default();
        m.shift = shift;
        m.ctrl = ctrl;
        m.alt = alt;
        m
    }

    // X / C / Period dispatch onto a background thread to keep the
    // event-tap callback fast (close/arrange can call out to AX and block
    // hundreds of ms). The tests use `wait_calls` to poll until the
    // background thread has logged its call.

    #[test]
    fn x_without_modifiers_closes_tab() {
        let (mock, module) = setup();
        assert!(module.on_key_down(KeyCode::X, &mods(false, false, false)));
        assert_eq!(mock.wait_calls(&[Call::CloseTab]), vec![Call::CloseTab]);
    }

    #[test]
    fn shift_x_closes_window() {
        let (mock, module) = setup();
        assert!(module.on_key_down(KeyCode::X, &mods(true, false, false)));
        assert_eq!(
            mock.wait_calls(&[Call::CloseWindow]),
            vec![Call::CloseWindow]
        );
    }

    #[test]
    fn ctrl_alt_x_kills_window() {
        let (mock, module) = setup();
        assert!(module.on_key_down(KeyCode::X, &mods(false, true, true)));
        assert_eq!(mock.wait_calls(&[Call::KillWindow]), vec![Call::KillWindow]);
    }

    #[test]
    fn c_arranges_windows_stacked() {
        let (mock, module) = setup();
        assert!(module.on_key_down(KeyCode::C, &mods(false, false, false)));
        let expected = vec![Call::ArrangeWindows(ArrangeMode::Stacked)];
        assert_eq!(mock.wait_calls(&expected), expected);
    }

    #[test]
    fn shift_c_arranges_windows_side_by_side() {
        let (mock, module) = setup();
        assert!(module.on_key_down(KeyCode::C, &mods(true, false, false)));
        let expected = vec![Call::ArrangeWindows(ArrangeMode::SideBySide)];
        assert_eq!(mock.wait_calls(&expected), expected);
    }

    #[test]
    fn period_restarts_application() {
        let (mock, module) = setup();
        assert!(module.on_key_down(KeyCode::Period, &mods(false, false, false)));
        assert_eq!(mock.wait_calls(&[Call::Restart]), vec![Call::Restart]);
    }

    #[test]
    fn alt_c_swaps_both_bindings_and_second_press_restores_them() {
        let (mock, module) = setup();
        for side_by_side in [true, false] {
            mock.clear();
            assert!(module.on_key_down(KeyCode::C, &mods(false, false, true)));
            assert_eq!(
                module
                    .state
                    .config
                    .read()
                    .unwrap()
                    .window_arrange_side_by_side,
                side_by_side
            );
            let mode = if side_by_side {
                ArrangeMode::SideBySide
            } else {
                ArrangeMode::Stacked
            };
            let expected = vec![Call::ArrangeWindows(mode)];
            assert_eq!(mock.wait_calls(&expected), expected);
            for shift in [false, true] {
                mock.clear();
                module.on_key_down(KeyCode::C, &mods(shift, false, false));
                let mode = if shift ^ side_by_side {
                    ArrangeMode::SideBySide
                } else {
                    ArrangeMode::Stacked
                };
                let expected = vec![Call::ArrangeWindows(mode)];
                assert_eq!(mock.wait_calls(&expected), expected);
            }
        }
    }

    #[test]
    fn saved_arrange_preference_applies_on_startup() {
        let mock = Arc::new(MockPlatform::new());
        let mut cfg = ClxConfig::default();
        cfg.window_arrange_side_by_side = true;
        let module = WindowManagerModule::new(mock.clone(), Arc::new(ClxState::new(cfg)));
        module.on_key_down(KeyCode::C, &Modifiers::default());
        let expected = vec![Call::ArrangeWindows(ArrangeMode::SideBySide)];
        assert_eq!(mock.wait_calls(&expected), expected);
    }

    #[test]
    fn z_press_returns_true_and_release_returns_true() {
        let (_mock, module) = setup();
        assert!(module.on_key_down(KeyCode::Z, &mods(false, false, false)));
        assert!(module.on_key_up(KeyCode::Z));
    }

    #[test]
    fn shift_z_press_returns_true_for_backward_cycle() {
        let (_mock, module) = setup();
        assert!(module.on_key_down(KeyCode::Z, &mods(true, false, false)));
        module.stop();
    }

    #[test]
    fn unmapped_key_returns_false_for_down_and_up() {
        let (mock, module) = setup();
        assert!(!module.on_key_down(KeyCode::A, &mods(false, false, false)));
        assert!(!module.on_key_up(KeyCode::A));
        assert!(mock.calls().is_empty());
    }

    #[test]
    fn is_mapped_key_recognises_handled_keys_only() {
        let (_, module) = setup();
        for k in [KeyCode::Z, KeyCode::X, KeyCode::C, KeyCode::Period] {
            assert!(module.is_mapped_key(k));
        }
        assert!(!module.is_mapped_key(KeyCode::A));
        assert!(!module.is_mapped_key(KeyCode::F1));
    }

    #[test]
    fn apply_speeds_updates_cycle_ratios_without_panicking() {
        let (_, module) = setup();
        let mut s = SpeedConfig::default();
        s.cursor_speed = 120.0;
        module.apply_speeds(&s);
    }

    #[test]
    fn tick_advances_cycle_without_panicking() {
        let (_, module) = setup();
        module.tick();
        module.stop();
    }
}
