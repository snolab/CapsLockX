//! LinuxPlatform – implements the `Platform` trait using evdev uinput.
//!
//! Call `init()` once at startup before any hook threads are spawned.
//! All output methods are thread-safe via the global `Mutex<VirtualDevice>`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use evdev::{
    uinput::VirtualDeviceBuilder, AttributeSet, EventType, InputEvent, Key, RelativeAxisType,
};
use once_cell::sync::OnceCell;

use capslockx_core::access::{Access, Allowed};
use capslockx_core::platform::{typed_key, ArrangeMode, MouseButton};
use capslockx_core::{KeyCode, Platform};

use crate::key_map::keycode_to_evdev_key;

// ── Global virtual device ─────────────────────────────────────────────────────

static VDEV: OnceCell<Mutex<evdev::uinput::VirtualDevice>> = OnceCell::new();

/// The name of the virtual device.
pub const NAME: &str = "CapsLockX";

/// The last key before the buttons of mice and game pads.
const KEY_MICMUTE: u16 = 248;

/// After each key of a longer row. What a program has not read is kept for it, but only
/// about a hundred events, and then all of them are lost.
const PACE: Duration = Duration::from_millis(2);

/// `Platform` counts in pixels, and a wheel in notches of three lines.
const PIXELS_PER_NOTCH: i32 = 48;

// ── Initialisation ────────────────────────────────────────────────────────────

/// Create the uinput virtual device.  Must be called once before any
/// `LinuxPlatform` methods are invoked.
pub fn init() {
    // Every key of a keyboard. The keys of the user come through here too, because clx has
    // grabbed the real keyboard, and the kernel drops what is not declared.
    let mut keys: AttributeSet<Key> = (1..=KEY_MICMUTE).map(Key).collect();

    // Mouse buttons
    keys.insert(Key(0x110)); // BTN_LEFT
    keys.insert(Key(0x111)); // BTN_RIGHT
    keys.insert(Key(0x112)); // BTN_MIDDLE

    // Relative axes for mouse movement and scrolling
    let mut axes = AttributeSet::<RelativeAxisType>::new();
    axes.insert(RelativeAxisType::REL_X);
    axes.insert(RelativeAxisType::REL_Y);
    axes.insert(RelativeAxisType::REL_WHEEL);
    axes.insert(RelativeAxisType::REL_HWHEEL);

    let vdev = VirtualDeviceBuilder::new()
        .expect("failed to open /dev/uinput (is the uinput module loaded?)")
        .name(NAME)
        .with_keys(&keys)
        .expect("failed to declare keys on virtual device")
        .with_relative_axes(&axes)
        .expect("failed to declare relative axes on virtual device")
        .build()
        .expect("failed to build VirtualDevice");

    if VDEV.set(Mutex::new(vdev)).is_err() {
        panic!("output::init() called more than once");
    }

    eprintln!("[CLX] uinput virtual device ready");
}

// ── Internal helpers ──────────────────────────────────────────────────────────

fn with_vdev<F: FnOnce(&mut evdev::uinput::VirtualDevice)>(f: F) {
    let guard = VDEV.get().expect("output::init() was not called");
    let mut dev = guard.lock().unwrap();
    f(&mut dev);
}

/// Emit a key press or release + SYN_REPORT to uinput.
fn emit_key(key: Key, pressed: bool) {
    with_vdev(|dev| {
        let value = if pressed { 1 } else { 0 };
        let events = [
            InputEvent::new_now(EventType::KEY, key.code(), value),
            InputEvent::new_now(EventType::SYNCHRONIZATION, 0, 0),
        ];
        dev.emit(&events)
            .unwrap_or_else(|e| eprintln!("[CLX] emit error: {e}"));
    });
}

/// Forward a raw event from the grabbed physical device to uinput.
/// Appends a SYN_REPORT so the consumer sees a complete event frame.
pub fn passthrough(event: InputEvent) {
    with_vdev(|dev| {
        let events = [event, InputEvent::new_now(EventType::SYNCHRONIZATION, 0, 0)];
        dev.emit(&events)
            .unwrap_or_else(|e| eprintln!("[CLX] passthrough emit error: {e}"));
    });
}

/// Turn a wheel. `rest` keeps the pixels that do not make a whole notch yet.
fn turn(wheel: RelativeAxisType, rest: &AtomicI32, pixels: i32) {
    let all = rest.fetch_add(pixels, Ordering::Relaxed) + pixels;
    let notches = all / PIXELS_PER_NOTCH;
    if notches == 0 {
        return;
    }
    rest.fetch_sub(notches * PIXELS_PER_NOTCH, Ordering::Relaxed);
    with_vdev(|dev| {
        let events = [
            InputEvent::new_now(EventType::RELATIVE, wheel.0, notches),
            InputEvent::new_now(EventType::SYNCHRONIZATION, 0, 0),
        ];
        dev.emit(&events)
            .unwrap_or_else(|e| eprintln!("[CLX] scroll error: {e}"));
    });
}

// ── LinuxPlatform ─────────────────────────────────────────────────────────────

pub struct LinuxPlatform;

impl LinuxPlatform {
    pub fn new() -> Self {
        Self
    }
}

/// Written by hand, there is no page for it yet.
fn settings() -> PathBuf {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")));
    config
        .unwrap_or_else(|| "/etc".into())
        .join("CapsLockX/config.json")
}

impl Platform for LinuxPlatform {
    // ── What programs may do ──────────────────────────────────────────────────

    fn allows(&self, what: Access) -> Result<(), String> {
        match what {
            Access::Keys | Access::Pointer => {
                let file = settings();
                let allowed = Allowed::from_settings(&file).unwrap_or(Allowed::NOTHING);
                allowed.check(what, Some(&file))
            }
            Access::Read | Access::Ocr | Access::Capture | Access::Outside => Err(
                "not_supported: reading the screen and pictures are not available on Linux yet"
                    .into(),
            ),
        }
    }

    // ── Keyboard output ───────────────────────────────────────────────────────

    fn key_down(&self, key: KeyCode) {
        if let Some(k) = keycode_to_evdev_key(key) {
            emit_key(k, true);
        }
    }

    fn key_up(&self, key: KeyCode) {
        if let Some(k) = keycode_to_evdev_key(key) {
            emit_key(k, false);
        }
    }

    fn key_tap_n(&self, key: KeyCode, n: i32) {
        // The cursor goes a few keys at a time, and has no time to wait for.
        let many = n > 8;
        for _ in 0..n.clamp(0, 128) {
            self.key_tap(key);
            if many {
                std::thread::sleep(PACE);
            }
        }
    }

    fn let_them_read(&self) {
        std::thread::sleep(PACE);
    }

    fn type_text(&self, text: &str) {
        for (key, shift) in text.chars().filter_map(typed_key) {
            match shift {
                true => self.key_tap_shifted(key),
                false => self.key_tap(key),
            }
            std::thread::sleep(PACE);
        }
    }

    // ── Mouse output ──────────────────────────────────────────────────────────

    fn mouse_move(&self, dx: i32, dy: i32) {
        with_vdev(|dev| {
            let events = [
                InputEvent::new_now(EventType::RELATIVE, RelativeAxisType::REL_X.0, dx),
                InputEvent::new_now(EventType::RELATIVE, RelativeAxisType::REL_Y.0, dy),
                InputEvent::new_now(EventType::SYNCHRONIZATION, 0, 0),
            ];
            dev.emit(&events)
                .unwrap_or_else(|e| eprintln!("[CLX] mouse_move error: {e}"));
        });
    }

    fn scroll_v(&self, delta: i32) {
        static REST: AtomicI32 = AtomicI32::new(0);
        turn(RelativeAxisType::REL_WHEEL, &REST, delta);
    }

    fn scroll_h(&self, delta: i32) {
        static REST: AtomicI32 = AtomicI32::new(0);
        turn(RelativeAxisType::REL_HWHEEL, &REST, delta);
    }

    fn mouse_button(&self, button: MouseButton, pressed: bool) {
        let key = match button {
            MouseButton::Left => Key(0x110),   // BTN_LEFT
            MouseButton::Right => Key(0x111),  // BTN_RIGHT
            MouseButton::Middle => Key(0x112), // BTN_MIDDLE
        };
        emit_key(key, pressed);
    }

    // ── Window management: no-op (avoids X11/Wayland dependency) ─────────────
    // Default implementations from the Platform trait are used.
    // An x11rb/xcb backend can override these later.

    fn cycle_windows(&self, _dir: i32) {}
    fn arrange_windows(&self, _mode: ArrangeMode) {}
    fn close_tab(&self) {
        self.key_tap_cmd_or_ctrl(KeyCode::W);
    }
    fn close_window(&self) {}
    fn kill_window(&self) {}
    fn set_window_transparent(&self, _alpha: u8) {}
    fn restore_window(&self) {}
    fn toggle_window_topmost(&self) {}
}
