use crate::acc_model::AccModel2D;
use crate::key_code::KeyCode;
use crate::platform::{MouseButton, Platform};
use crate::state::{ClxState, SpeedConfig};
use std::sync::atomic::{AtomicBool, Ordering};
/// CLX-Mouse – virtual mouse via WASD + QE buttons + RF scroll (R+F chord = middle button).
use std::sync::Arc;

pub struct MouseModule {
    mouse_model: AccModel2D,
    scroll_model: AccModel2D,
    left_btn: Arc<AtomicBool>,
    right_btn: Arc<AtomicBool>,
    middle_btn: Arc<AtomicBool>,
    r_held: AtomicBool,
    f_held: AtomicBool,
    platform: Arc<dyn Platform>,
}

impl MouseModule {
    pub fn new(platform: Arc<dyn Platform>, state: Arc<ClxState>) -> Self {
        let speed = state.config.read().unwrap().speed.clone();
        let left_btn = Arc::new(AtomicBool::new(false));
        let right_btn = Arc::new(AtomicBool::new(false));
        let middle_btn = Arc::new(AtomicBool::new(false));

        let (p, s) = (Arc::clone(&platform), Arc::clone(&state));
        let mouse_model = AccModel2D::new(
            Arc::new(move |dx, dy, phase| mouse_action(&*p, &s, dx, dy, phase)),
            speed.mouse_speed,
            speed.mouse_speed,
            f64::INFINITY,
        );
        let (p, s) = (Arc::clone(&platform), Arc::clone(&state));
        let scroll_model = AccModel2D::new(
            Arc::new(move |dx, dy, phase| scroll_action(&*p, &s, dx, dy, phase)),
            speed.scroll_speed,
            speed.scroll_speed,
            f64::INFINITY,
        );
        // WASD drives the pointer, R/F the wheel; a lost key-up would leave the
        // pointer sliding forever. See `modules::key_watchdog`.
        // DISABLED 2026-09-22: mouse_model.set_watchdog(super::key_watchdog(
        //             Arc::clone(&platform),
        //             &[KeyCode::W, KeyCode::A, KeyCode::S, KeyCode::D],
        //         ));
        // DISABLED 2026-09-22: scroll_model.set_watchdog(super::key_watchdog(
        //             Arc::clone(&platform),
        //             &[KeyCode::R, KeyCode::F],
        //         ));
        Self {
            mouse_model,
            scroll_model,
            left_btn,
            right_btn,
            middle_btn,
            r_held: AtomicBool::new(false),
            f_held: AtomicBool::new(false),
            platform,
        }
    }

    pub fn apply_speeds(&self, s: &SpeedConfig) {
        self.mouse_model
            .set_ratios(s.mouse_speed, s.mouse_speed, f64::INFINITY);
        self.scroll_model
            .set_ratios(s.scroll_speed, s.scroll_speed, f64::INFINITY);
    }

    /// Advance AccModel physics by one step (called by WASM adapter tick loop).
    pub fn tick(&self) {
        self.mouse_model.tick_once();
        self.scroll_model.tick_once();
    }

    pub fn stop(&self) {
        self.mouse_model.stop();
        self.scroll_model.stop();
        if self.left_btn.swap(false, Ordering::Relaxed) {
            self.platform.mouse_button(MouseButton::Left, false);
        }
        if self.right_btn.swap(false, Ordering::Relaxed) {
            self.platform.mouse_button(MouseButton::Right, false);
        }
        if self.middle_btn.swap(false, Ordering::Relaxed) {
            self.platform.mouse_button(MouseButton::Middle, false);
        }
        self.r_held.store(false, Ordering::Relaxed);
        self.f_held.store(false, Ordering::Relaxed);
    }

    pub fn refresh_held_key(&self, key: KeyCode) {
        let (model, direction) = match key {
            KeyCode::A => (&self.mouse_model, 0),
            KeyCode::D => (&self.mouse_model, 1),
            KeyCode::W => (&self.mouse_model, 2),
            KeyCode::S => (&self.mouse_model, 3),
            KeyCode::R => (&self.scroll_model, 2),
            KeyCode::F => (&self.scroll_model, 3),
            _ => return,
        };
        model.refresh_direction(direction);
    }

    pub fn on_key_down(&self, key: KeyCode) -> bool {
        match key {
            KeyCode::W => {
                self.mouse_model.press_up();
                true
            }
            KeyCode::S => {
                self.mouse_model.press_down();
                true
            }
            KeyCode::A => {
                self.mouse_model.press_left();
                true
            }
            KeyCode::D => {
                self.mouse_model.press_right();
                true
            }
            KeyCode::Q => {
                if !self.right_btn.swap(true, Ordering::Relaxed) {
                    self.platform.mouse_button(MouseButton::Right, true);
                }
                true
            }
            KeyCode::E => {
                if !self.left_btn.swap(true, Ordering::Relaxed) {
                    self.platform.mouse_button(MouseButton::Left, true);
                }
                true
            }
            // R+F held together = middle button (matches AHK CLX-Mouse).
            // Scrolling stops while the chord is held; the button releases
            // only once BOTH keys are up.
            KeyCode::R => {
                self.r_held.store(true, Ordering::Relaxed);
                if self.middle_btn.load(Ordering::Relaxed) {
                    // re-press while chord active: swallow, keep middle held
                } else if self.f_held.load(Ordering::Relaxed) {
                    self.enter_middle_chord();
                } else {
                    self.scroll_model.press_up();
                }
                true
            }
            KeyCode::F => {
                self.f_held.store(true, Ordering::Relaxed);
                if self.middle_btn.load(Ordering::Relaxed) {
                    // re-press while chord active: swallow, keep middle held
                } else if self.r_held.load(Ordering::Relaxed) {
                    self.enter_middle_chord();
                } else {
                    self.scroll_model.press_down();
                }
                true
            }
            _ => false,
        }
    }

    fn enter_middle_chord(&self) {
        self.scroll_model.release_up();
        self.scroll_model.release_down();
        if !self.middle_btn.swap(true, Ordering::Relaxed) {
            self.platform.mouse_button(MouseButton::Middle, true);
        }
    }

    pub fn on_key_up(&self, key: KeyCode) -> bool {
        match key {
            KeyCode::W => {
                self.mouse_model.release_up();
                true
            }
            KeyCode::S => {
                self.mouse_model.release_down();
                true
            }
            KeyCode::A => {
                self.mouse_model.release_left();
                true
            }
            KeyCode::D => {
                self.mouse_model.release_right();
                true
            }
            KeyCode::Q => {
                if self.right_btn.swap(false, Ordering::Relaxed) {
                    self.platform.mouse_button(MouseButton::Right, false);
                }
                true
            }
            KeyCode::E => {
                if self.left_btn.swap(false, Ordering::Relaxed) {
                    self.platform.mouse_button(MouseButton::Left, false);
                }
                true
            }
            KeyCode::R => {
                self.r_held.store(false, Ordering::Relaxed);
                if self.middle_btn.load(Ordering::Relaxed) {
                    self.maybe_release_middle_chord();
                } else {
                    self.scroll_model.release_up();
                }
                true
            }
            KeyCode::F => {
                self.f_held.store(false, Ordering::Relaxed);
                if self.middle_btn.load(Ordering::Relaxed) {
                    self.maybe_release_middle_chord();
                } else {
                    self.scroll_model.release_down();
                }
                true
            }
            _ => false,
        }
    }

    fn maybe_release_middle_chord(&self) {
        if self.r_held.load(Ordering::Relaxed) || self.f_held.load(Ordering::Relaxed) {
            return; // one key still down: keep middle button held
        }
        if self.middle_btn.swap(false, Ordering::Relaxed) {
            self.platform.mouse_button(MouseButton::Middle, false);
        }
    }

    pub fn is_mapped_key(&self, key: KeyCode) -> bool {
        matches!(
            key,
            KeyCode::W
                | KeyCode::A
                | KeyCode::S
                | KeyCode::D
                | KeyCode::Q
                | KeyCode::E
                | KeyCode::R
                | KeyCode::F
        )
    }
}

fn mouse_action(p: &dyn Platform, s: &ClxState, dx: i32, dy: i32, phase: &str) {
    if !s.is_clx_active() {
        return;
    }
    if phase == "MOVE" && (dx != 0 || dy != 0) {
        // Shift = precision mode: clamp to ±1 pixel (matches AHK behaviour).
        if s.is_shift_held() {
            p.mouse_move(dx.signum(), dy.signum());
        } else {
            p.mouse_move(dx, dy);
        }
    }
}

fn scroll_action(p: &dyn Platform, s: &ClxState, _dx: i32, dy: i32, phase: &str) {
    if !s.is_clx_active() || phase != "MOVE" {
        return;
    }
    // delta is in pixels (platform adapters convert to native units).
    // scroll_speed controls the rate via AccModel — no extra multiplier needed.
    if s.is_shift_held() {
        // Shift+R/F → horizontal scroll. R=left, F=right.
        if dy != 0 {
            p.scroll_h(-dy);
        }
    } else {
        // R/F → vertical scroll.
        if dy != 0 {
            p.scroll_v(-dy);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::ClxConfig;
    use crate::test_platform::{Call, MockPlatform};
    use std::sync::Arc;
    use std::thread::sleep;
    use std::time::Duration;

    /// Without a ticker thread: a test moves the motion on with `m.tick()`.
    fn setup() -> (Arc<MockPlatform>, Arc<ClxState>, MouseModule) {
        crate::acc_model::set_external_tick(true);
        let plat = Arc::new(MockPlatform::new());
        let state = Arc::new(ClxState::new(ClxConfig::default()));
        state.enter_fn_mode();
        let module = MouseModule::new(plat.clone() as Arc<dyn Platform>, state.clone());
        (plat, state, module)
    }

    #[test]
    fn is_mapped_key_recognises_wasd_qe_rf() {
        let (_p, _s, m) = setup();
        for k in [
            KeyCode::W,
            KeyCode::A,
            KeyCode::S,
            KeyCode::D,
            KeyCode::Q,
            KeyCode::E,
            KeyCode::R,
            KeyCode::F,
        ] {
            assert!(m.is_mapped_key(k));
        }
    }

    #[test]
    fn is_mapped_key_rejects_unmapped() {
        let (_p, _s, m) = setup();
        for k in [
            KeyCode::H,
            KeyCode::J,
            KeyCode::Space,
            KeyCode::Enter,
            KeyCode::B,
        ] {
            assert!(!m.is_mapped_key(k));
        }
    }

    #[test]
    fn on_key_down_returns_true_for_mapped() {
        let (_p, _s, m) = setup();
        for k in [
            KeyCode::W,
            KeyCode::A,
            KeyCode::S,
            KeyCode::D,
            KeyCode::Q,
            KeyCode::E,
            KeyCode::R,
            KeyCode::F,
        ] {
            assert!(m.on_key_down(k));
        }
        m.stop();
    }

    #[test]
    fn on_key_down_returns_false_for_unmapped() {
        let (_p, _s, m) = setup();
        assert!(!m.on_key_down(KeyCode::H));
        assert!(!m.on_key_down(KeyCode::Enter));
    }

    #[test]
    fn on_key_up_returns_true_for_mapped() {
        let (_p, _s, m) = setup();
        for k in [
            KeyCode::W,
            KeyCode::A,
            KeyCode::S,
            KeyCode::D,
            KeyCode::Q,
            KeyCode::E,
            KeyCode::R,
            KeyCode::F,
        ] {
            assert!(m.on_key_up(k));
        }
    }

    #[test]
    fn on_key_up_returns_false_for_unmapped() {
        let (_p, _s, m) = setup();
        assert!(!m.on_key_up(KeyCode::H));
    }

    #[test]
    fn q_press_emits_right_button_down() {
        let (plat, _s, m) = setup();
        m.on_key_down(KeyCode::Q);
        assert!(plat
            .calls()
            .contains(&Call::MouseButton(MouseButton::Right, true)));
    }

    #[test]
    fn q_release_emits_right_button_up() {
        let (plat, _s, m) = setup();
        m.on_key_down(KeyCode::Q);
        plat.clear();
        m.on_key_up(KeyCode::Q);
        assert!(plat
            .calls()
            .contains(&Call::MouseButton(MouseButton::Right, false)));
    }

    #[test]
    fn e_press_emits_left_button_down() {
        let (plat, _s, m) = setup();
        m.on_key_down(KeyCode::E);
        assert!(plat
            .calls()
            .contains(&Call::MouseButton(MouseButton::Left, true)));
    }

    #[test]
    fn e_release_emits_left_button_up() {
        let (plat, _s, m) = setup();
        m.on_key_down(KeyCode::E);
        plat.clear();
        m.on_key_up(KeyCode::E);
        assert!(plat
            .calls()
            .contains(&Call::MouseButton(MouseButton::Left, false)));
    }

    #[test]
    fn duplicate_q_press_does_not_emit_twice() {
        let (plat, _s, m) = setup();
        m.on_key_down(KeyCode::Q);
        m.on_key_down(KeyCode::Q);
        let count = plat.count(|c| matches!(c, Call::MouseButton(MouseButton::Right, true)));
        assert_eq!(count, 1);
    }

    #[test]
    fn duplicate_e_press_does_not_emit_twice() {
        let (plat, _s, m) = setup();
        m.on_key_down(KeyCode::E);
        m.on_key_down(KeyCode::E);
        let count = plat.count(|c| matches!(c, Call::MouseButton(MouseButton::Left, true)));
        assert_eq!(count, 1);
    }

    #[test]
    fn release_without_press_emits_nothing() {
        let (plat, _s, m) = setup();
        m.on_key_up(KeyCode::Q);
        m.on_key_up(KeyCode::E);
        let count = plat.count(|c| matches!(c, Call::MouseButton(_, _)));
        assert_eq!(count, 0);
    }

    #[test]
    fn stop_releases_held_buttons() {
        let (plat, _s, m) = setup();
        m.on_key_down(KeyCode::Q);
        m.on_key_down(KeyCode::E);
        plat.clear();
        m.stop();
        let calls = plat.calls();
        assert!(calls.contains(&Call::MouseButton(MouseButton::Right, false)));
        assert!(calls.contains(&Call::MouseButton(MouseButton::Left, false)));
    }

    #[test]
    fn stop_with_no_buttons_held_does_not_emit_button_release() {
        let (plat, _s, m) = setup();
        m.stop();
        let count = plat.count(|c| matches!(c, Call::MouseButton(_, _)));
        assert_eq!(count, 0);
    }

    #[test]
    fn stop_is_idempotent_for_buttons() {
        let (plat, _s, m) = setup();
        m.on_key_down(KeyCode::Q);
        m.stop();
        plat.clear();
        m.stop();
        let count = plat.count(|c| matches!(c, Call::MouseButton(_, _)));
        assert_eq!(count, 0);
    }

    #[test]
    fn rf_chord_presses_middle_button() {
        let (plat, _s, m) = setup();
        m.on_key_down(KeyCode::R);
        m.on_key_down(KeyCode::F);
        assert!(plat
            .calls()
            .contains(&Call::MouseButton(MouseButton::Middle, true)));
    }

    #[test]
    fn fr_chord_presses_middle_button() {
        let (plat, _s, m) = setup();
        m.on_key_down(KeyCode::F);
        m.on_key_down(KeyCode::R);
        assert!(plat
            .calls()
            .contains(&Call::MouseButton(MouseButton::Middle, true)));
    }

    #[test]
    fn middle_button_stays_held_until_both_keys_released() {
        let (plat, _s, m) = setup();
        m.on_key_down(KeyCode::R);
        m.on_key_down(KeyCode::F);
        plat.clear();
        m.on_key_up(KeyCode::R);
        assert_eq!(
            plat.count(|c| matches!(c, Call::MouseButton(MouseButton::Middle, false))),
            0,
            "middle must stay held while F is still down"
        );
        m.on_key_up(KeyCode::F);
        assert!(plat
            .calls()
            .contains(&Call::MouseButton(MouseButton::Middle, false)));
    }

    #[test]
    fn rf_chord_emits_middle_press_only_once() {
        let (plat, _s, m) = setup();
        m.on_key_down(KeyCode::R);
        m.on_key_down(KeyCode::F);
        m.on_key_down(KeyCode::F); // key repeat
        m.on_key_down(KeyCode::R); // key repeat
        let count = plat.count(|c| matches!(c, Call::MouseButton(MouseButton::Middle, true)));
        assert_eq!(count, 1);
    }

    #[test]
    fn single_r_release_after_chord_does_not_scroll_release_middle() {
        let (plat, _s, m) = setup();
        m.on_key_down(KeyCode::R);
        m.on_key_down(KeyCode::F);
        m.on_key_up(KeyCode::F);
        m.on_key_up(KeyCode::R);
        // exactly one down + one up, in order
        assert_eq!(
            plat.count(|c| matches!(c, Call::MouseButton(MouseButton::Middle, true))),
            1
        );
        assert_eq!(
            plat.count(|c| matches!(c, Call::MouseButton(MouseButton::Middle, false))),
            1
        );
    }

    #[test]
    fn scroll_works_again_after_middle_chord() {
        let (plat, _s, m) = setup();
        m.on_key_down(KeyCode::R);
        m.on_key_down(KeyCode::F);
        m.on_key_up(KeyCode::R);
        m.on_key_up(KeyCode::F);
        plat.clear();
        // a fresh single-key press must scroll, not re-trigger middle
        m.on_key_down(KeyCode::R);
        for _ in 0..20 {
            sleep(Duration::from_millis(5));
            m.tick();
        }
        m.on_key_up(KeyCode::R);
        m.stop();
        assert!(plat.count(|c| matches!(c, Call::ScrollV(_))) > 0);
        assert_eq!(
            plat.count(|c| matches!(c, Call::MouseButton(MouseButton::Middle, _))),
            0
        );
    }

    #[test]
    fn stop_releases_held_middle_button() {
        let (plat, _s, m) = setup();
        m.on_key_down(KeyCode::R);
        m.on_key_down(KeyCode::F);
        plat.clear();
        m.stop();
        assert!(plat
            .calls()
            .contains(&Call::MouseButton(MouseButton::Middle, false)));
    }

    #[test]
    fn apply_speeds_does_not_panic() {
        let (_p, _s, m) = setup();
        let cfg = SpeedConfig {
            mouse_speed: 800.0,
            scroll_speed: 400.0,
            ..SpeedConfig::default()
        };
        m.apply_speeds(&cfg);
    }

    #[test]
    fn tick_does_not_panic_when_idle() {
        let (_p, _s, m) = setup();
        m.tick();
        m.tick();
    }

    #[test]
    fn wasd_eventually_emits_mouse_move() {
        let (plat, _s, m) = setup();
        m.on_key_down(KeyCode::D);
        let mut found = false;
        for _ in 0..200 {
            sleep(Duration::from_millis(5));
            m.tick();
            if plat.count(|c| matches!(c, Call::MouseMove(_, _))) > 0 {
                found = true;
                break;
            }
        }
        m.on_key_up(KeyCode::D);
        m.stop();
        assert!(found, "expected MouseMove call after holding D");
    }

    #[test]
    fn rf_eventually_emits_scroll_v() {
        let (plat, _s, m) = setup();
        m.on_key_down(KeyCode::R);
        let mut found = false;
        for _ in 0..200 {
            sleep(Duration::from_millis(5));
            m.tick();
            if plat.count(|c| matches!(c, Call::ScrollV(_))) > 0 {
                found = true;
                break;
            }
        }
        m.on_key_up(KeyCode::R);
        m.stop();
        assert!(found, "expected ScrollV call after holding R");
    }

    #[test]
    fn shift_held_with_rf_emits_horizontal_scroll() {
        let (plat, state, m) = setup();
        state.set_shift_held(true);
        m.on_key_down(KeyCode::F);
        let mut found = false;
        for _ in 0..200 {
            sleep(Duration::from_millis(5));
            m.tick();
            if plat.count(|c| matches!(c, Call::ScrollH(_))) > 0 {
                found = true;
                break;
            }
        }
        m.on_key_up(KeyCode::F);
        state.set_shift_held(false);
        m.stop();
        assert!(found, "expected ScrollH call when Shift+F held");
    }

    #[test]
    fn shift_held_with_wasd_clamps_movement_to_unit() {
        let (plat, state, m) = setup();
        let largest = |ticks: usize| {
            plat.clear();
            for _ in 0..ticks {
                sleep(Duration::from_millis(5));
                m.tick();
            }
            plat.calls()
                .iter()
                .map(|c| match c {
                    Call::MouseMove(dx, dy) => dx.abs().max(dy.abs()),
                    _ => 0,
                })
                .max()
                .unwrap_or(0)
        };
        state.set_shift_held(true);
        m.on_key_down(KeyCode::D);
        assert_eq!(largest(60), 1, "Shift must limit each move to one pixel");
        // The same motion without Shift is faster, so the limit did something.
        state.set_shift_held(false);
        assert!(largest(60) > 1);
        m.on_key_up(KeyCode::D);
        m.stop();
    }

    #[test]
    fn inactive_clx_state_suppresses_mouse_action() {
        crate::acc_model::set_external_tick(true);
        let plat = Arc::new(MockPlatform::new());
        let state = Arc::new(ClxState::new(ClxConfig::default()));
        let module = MouseModule::new(plat.clone() as Arc<dyn Platform>, state.clone());
        module.on_key_down(KeyCode::D);
        for _ in 0..40 {
            sleep(Duration::from_millis(5));
            module.tick();
        }
        module.on_key_up(KeyCode::D);
        module.stop();
        let count = plat.count(|c| matches!(c, Call::MouseMove(_, _)));
        assert_eq!(count, 0, "no MouseMove should fire when CLX inactive");
    }

    #[test]
    fn inactive_clx_state_suppresses_scroll_action() {
        crate::acc_model::set_external_tick(true);
        let plat = Arc::new(MockPlatform::new());
        let state = Arc::new(ClxState::new(ClxConfig::default()));
        let module = MouseModule::new(plat.clone() as Arc<dyn Platform>, state.clone());
        module.on_key_down(KeyCode::R);
        for _ in 0..40 {
            sleep(Duration::from_millis(5));
            module.tick();
        }
        module.on_key_up(KeyCode::R);
        module.stop();
        let count = plat.count(|c| matches!(c, Call::ScrollV(_)) || matches!(c, Call::ScrollH(_)));
        assert_eq!(count, 0);
    }
}
