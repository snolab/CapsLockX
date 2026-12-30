# CapsLockX – Rust workspace

CapsLockX 2.x: a **platform-agnostic core library** and one **adapter per system**.

## Crates

| Folder | Crate | What it is |
|---|---|---|
| `core/` | `capslockx-core` | the engine, the key modules, the `Platform` trait, and optional voice and AI code |
| `ipc/` | `clx-ipc` | the local socket of a running CapsLockX, and the small client `clx-do` |
| `autostart/` | `clx-autostart` | start at login on Windows (Task Scheduler) |
| `adapters/windows/` | `capslockx-windows` | keyboard hook `WH_KEYBOARD_LL`, output with `SendInput` |
| `adapters/macos/` | `capslockx-macos` | keyboard hook `CGEventTap`, output with `CGEventPost` |
| `adapters/linux/` | `capslockx-linux` | input with `evdev`, output with `uinput` |
| `adapters/browser/` | `capslockx-browser` | WebAssembly demo; the build has been broken since 2026-03 |
| `tools/screen-reader/` | `clx-screen-reader` | reads the text of all visible windows on Windows, a tool for developers (`clx.exe read-screen-text`) |
| `tools/clx-prompt-slint/`, `tools/clx-prefs-slint/` | same as the folder | the question and Preferences windows on Windows, built into `clx.exe` |

The core compiles for every system. Most of it calls no system functions; the voice modules are the exception.

Where to look first: `core/src/engine.rs` (every key event passes through it), `core/src/state.rs` (settings and modes), `core/src/modules/` (one file per group of keys), `core/src/platform.rs` (what an adapter must do).

## Features

| Feature | What it adds |
|---|---|
| (none) | keys, mouse and windows only. This is the default. |
| `voice` | voice input: starts `otoji`, which recognizes the speech, and installs it if it is missing |
| `stt` | whisper.cpp and SenseVoice, only for the test programs in `core/src/bin`; needs CMake |
| `ai` | the parts that talk to a language model over the network: chat, cloud speech to text |
| `local-llm` | a language model inside the program (llama.cpp); needs CMake; `-cuda`, `-vulkan` and `-metal` use the graphics chip |

The macOS adapter has the feature `full`, for `voice` and `ai` together, and `stt` for one test program. The other adapters have none.

## Build and test

Run these in `rs/`. [ci-rust.yml](../.github/workflows/ci-rust.yml) runs the same checks.

```sh
# Windows: makes target/release/clx.exe and clx-do.exe
cargo build -p capslockx-windows -p clx-ipc --release
cargo build -p capslockx-windows --profile release-fast   # quicker to build, for trying things out
cargo test -p clx-ipc -p capslockx-core -p capslockx-windows

# Linux: makes target/release/capslockx
sudo apt-get install libasound2-dev pkg-config
cargo build -p capslockx-linux --release
cargo test -p clx-ipc -p capslockx-core -p capslockx-linux

# macOS: test here, but build from the top folder, see below
cargo test -p clx-ipc -p capslockx-core -p capslockx-macos
```

On macOS use the scripts in the top folder. They also sign the program, and macOS ties its permissions to the signature: `./scripts/setup-mac.sh` the first time, `./build.sh` after that. Both restart CapsLockX.

## How adapters work

Each platform adapter is responsible for **three things**:

### 1. Hooking into keyboard events

| Platform | Mechanism |
|----------|-----------|
| **Windows** | `WH_KEYBOARD_LL` (low-level hook) |
| **macOS** | `CGEventTap` |
| **Linux** | `evdev` and `uinput` |
| **Browser** | `window.addEventListener('keydown', handler, {capture:true})` compiled to WASM |
| **Android** (not built) | `AccessibilityService` / `InputMethodService` |

### 2. Converting native keys and calling the engine

```rust
// pseudo-code (same pattern for every adapter)
let code = platform_keycode_to_KeyCode(native_event.key);
match engine.on_key_event(code, pressed) {
    CoreResponse::Suppress    => prevent_default(native_event),
    CoreResponse::PassThrough => pass_through(native_event),
}
```

### 3. Implementing the `Platform` trait

```rust
impl Platform for MyPlatform {
    fn key_down(&self, key: KeyCode) { /* inject synthetic key press */ }
    fn key_up(&self, key: KeyCode)   { /* inject synthetic key release */ }
    fn mouse_move(&self, dx: i32, dy: i32) { /* move cursor */ }
    // optional window management: cycle_windows, arrange_windows, …
}
```

Window management methods have default no-op implementations, so adapters
that don't support them (e.g. browser) compile without extra code.

## Keys

[docs/keys.md](../docs/keys.md) lists the keys and the systems they work on.

`CapsLock` and `Space` are triggers from the start. `Insert`, `ScrollLock` and right `Alt` can be switched on in the settings. A short tap on a trigger gives its normal key (Caps Lock on or off, or a space). `CapsLock` and `Space` together make the number row F1 to F12, and lock CLX mode when both are up again. A tap on either trigger ends the lock.
