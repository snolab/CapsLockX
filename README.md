# CapsLockX 2.0

> Hold `CapsLock` or `Space` + a key. Navigate without leaving home row, dictate by voice, let an LLM drive your computer.

**CapsLockX** is a cross-platform keyboard productivity layer in Rust. The original AutoHotkey 1.x script (Windows only) lives on as [release v1.35.0](https://github.com/snolab/CapsLockX/releases/tag/v1.35.0); the `main` branch here is the 2.0 ground-up rewrite that runs on macOS and Windows, and experimentally on Linux.

- 🌐 [capslockx.com](https://capslockx.com) — landing site
- 📖 [snolab.github.io/CapsLockX](https://snolab.github.io/CapsLockX/) — docs (multi-language)
- ⌨️ [All keys, per system](./docs/keys.md)
- 🛟 [Help](./docs/help.md) — how to stop it, and what to do when something does not work
- 🔒 [Privacy](./docs/privacy.md) — no telemetry; what is stored and what is sent
- 📜 [Core trigger behaviors spec](https://snolab.github.io/CapsLockX/2026-05-15-core-behaviors.html)

[![GitHub license](https://img.shields.io/github/license/snolab/CapsLockX)](./LICENSE.md)
![GitHub top language](https://img.shields.io/github/languages/top/snolab/CapsLockX)
![GitHub commit activity](https://img.shields.io/github/commit-activity/m/snolab/CapsLockX)
[![GitHub stars](https://img.shields.io/github/stars/snolab/CapsLockX)](https://github.com/snolab/CapsLockX/stargazers)
![GitHub release](https://img.shields.io/github/v/release/snolab/CapsLockX)
![GitHub all releases](https://img.shields.io/github/downloads/snolab/CapsLockX/total)

---

## What it does

| Trigger | Cluster | Result |
|---|---|---|
| `Space+HJKL` | Editing | Vim-style cursor motion (← ↓ ↑ →) |
| `Space+YUIO` | Editing | Home / PageDown / PageUp / End |
| `Space+G` / `Space+T` / `Space+N`/`P` | Editing | Enter / Delete / Tab / Shift+Tab |
| `Space+WASD` / `QE` / `RF` | Mouse | Move (accelerated) / right+left click / scroll up+down |
| `Space+Z` / `X` / `C` | Windows | Cycle / close / tile (Shift modifies); on Linux only `X` |
| `Space+Alt+C` | Windows | Swap and save C / Shift+C modes, then arrange once using the new default (since 2.2 beta) |
| `Space+1`–`9` | Windows | Switch virtual desktop (Windows; macOS, not in a release yet) |
| `Space+V` | **AI** | Voice dictation (macOS, needs [otoji](https://github.com/snomiao/otoji)) |
| `Space+B` | **AI** | Brainstorm chat overlay (macOS, needs [Ollama](https://ollama.com)) |
| `Space+M` | **AI** | Agent mode: shows a message only for now, use `clx agent` (macOS) |
| `Space+CapsLock` (chord) | — | Lock into CLX mode until tapped again; while both are held, `1`–`0`, `-`, `=` are F1–F12 |
| `Esc` | — | Dismiss overlays |

CapsLock does the same as Space in this table. **Start with CapsLock**: it waits for the second key as long as you like, while Space needs it within 0.2 seconds, or it types spaces. The trigger goes down before Shift, Ctrl, Alt or Cmd.

[All keys](./docs/keys.md) has a column for each system. The [trigger behaviors spec](https://snolab.github.io/CapsLockX/2026-05-15-core-behaviors.html) has the details.

---

## Platforms

| Platform | Status | Adapter |
|---|---|---|
| **macOS** (Apple Silicon & Intel) | ✅ Available | `rs/adapters/macos` — CGEventTap + AppKit, ad-hoc signed (no paid Apple certificate yet) |
| **Windows** (2.x Rust, 10 and 11, x86_64) | ✅ Available | `rs/adapters/windows` — WH_KEYBOARD_LL + SendInput |
| **Linux** (Wayland & X11, x86_64) | 🧪 Experimental: digits, `Esc` and punctuation cannot be typed while it runs | `rs/adapters/linux` — evdev + uinput |
| **Windows** (1.x AHK) | Old version | [release v1.35.0](https://github.com/snolab/CapsLockX/releases/tag/v1.35.0) |
| **Browser** (WASM demo) | 🧪 Experimental | `rs/adapters/browser` |

---

## Quick start

One line in a terminal installs the newest version, at the moment a 2.2 beta:

```bash
# macOS and Linux
curl -fsSL https://raw.githubusercontent.com/snolab/CapsLockX/beta/scripts/install.sh | bash
```

```powershell
# Windows, in PowerShell
irm https://raw.githubusercontent.com/snolab/CapsLockX/beta/scripts/install.ps1 | iex
```

On a Mac, then start CapsLockX from the Applications folder and give it the Accessibility permission. On Linux, read [the Linux section](./docs/installation.md#linux) first.

For the stable version 2.1.0, download a file as described below. npm and Chocolatey are not usable at the moment.

### macOS

1. Run `brew install openssl@3`. The 2.1.0 files need this library from [Homebrew](https://brew.sh).
2. Download and open the `.pkg` for [Apple chips](https://github.com/snolab/CapsLockX/releases/download/v2.1.0/CapsLockX-2.1.0-macos-arm64.pkg) or [Intel chips](https://github.com/snolab/CapsLockX/releases/download/v2.1.0/CapsLockX-2.1.0-macos-x86_64.pkg). macOS blocks it at first, because CapsLockX has no paid Apple certificate yet: choose **Open Anyway** in System Settings → Privacy & Security.
3. Start CapsLockX from the Applications folder.

Grant **Accessibility** permission when prompted (System Settings → Privacy & Security → Accessibility). macOS 27 gives it [another name](./docs/installation.md#permissions). `Space+V` also needs **Microphone**: otoji asks for it, or CapsLockX if otoji is not installed.

### Windows

1. Download and open [CapsLockX-setup-windows-x86_64.exe](https://github.com/snolab/CapsLockX/releases/latest/download/CapsLockX-setup-windows-x86_64.exe). Windows may warn you, because CapsLockX has no paid certificate yet: choose **More info**, then **Run anyway**.
2. Start CapsLockX from the Start menu.

### Linux (experimental)

Download [CapsLockX-setup-linux-x86_64.deb](https://github.com/snolab/CapsLockX/releases/latest/download/CapsLockX-setup-linux-x86_64.deb). It needs a permission rule first, and digits, `Esc` and punctuation cannot be typed while it runs. Read [the Linux section](./docs/installation.md#linux) before you start it.

See [docs/installation.md](./docs/installation.md) for the portable zip, permissions, source builds and how to uninstall.

---

## AI features

These work only on a Mac, with the app from the `.pkg` or `.zip` file. To type what you say, `Space+V` needs the separate program [otoji](https://github.com/snomiao/otoji); without it, a tap shows live subtitles only. The Gemini fallback works only if you give it a key. [Privacy](./docs/privacy.md) says what each feature sends.

### `Space+V` — Voice dictation

Hold to talk push-to-talk style, tap to leave it on. The pipeline:

1. **STT** — SenseVoice (local) or whisper.cpp; Gemini cloud as fallback. Mic and system-audio tracks transcribed in parallel.
2. **Polish chain** — short utterances (≤15 chars or ≤5 s) return raw to avoid LLM-induced CER regressions; longer dictation flows through MLX (Qwen 2.5-3B local) or an LLM corrector.
3. **Translation** (optional) — learning / interpreter / chat / conversation presets.
4. **TTS** — ElevenLabs → Gemini → OpenAI → msedge-tts → native, with automatic fallback.

### `Space+B` — Brainstorm chat

Ask a question, and the answer appears in an overlay panel. It needs [Ollama](https://ollama.com) running on your Mac; cloud keys from Preferences are not used yet. The answer is also read aloud by a cloud voice, so its text leaves your Mac. The history is kept between sessions only if you tick "Keep histories".

### `clx agent` — LLM agent

`Space+M` only shows a message for now; use the command in a terminal. It needs a Gemini key in `GEMINI_API_KEY`. In 2.1.0 you must also have saved Preferences once; later versions take the key from Preferences too.

Describe a task; the agent reads the front window (AX tree) and a small screenshot, sends both to Google Gemini, and operates the UI via the CLX command language:

```
k a              tap key 'a'
k c-c            Ctrl+C   (s=shift, c=ctrl, a=alt, w=cmd; macOS w=Cmd)
k "text"         type a string
m 400 300 c      move mouse to (400, 300) + click
wf "Save" 3s     wait up to 3 s for "Save" in the AX tree
scan ID x y w h dark>N { k key }   60 Hz pixel reflex
```

The app installs no `clx` command, so use `/Applications/CapsLockX.app/Contents/MacOS/clx` instead of `clx`. `Ctrl+C` stops the agent.

```bash
clx agent --tree                    # AX tree of frontmost app
clx agent --prompt "open notes and write today's date"
clx dino                            # auto-play Chrome Dino
clx observe                         # screenshot + Gemini Vision description
clx ocr                             # Apple Vision OCR (needs Python with pyobjc-framework-Vision)
```

In a source checkout, the system prompt is editable at [`skills/clx-agent/SKILL.md`](./skills/clx-agent/SKILL.md) — no rebuild needed.

---

## Architecture

```
rs/
  core/                    platform-agnostic engine + modules
    src/engine.rs          key router (trigger detection, bypass, chord lock)
    src/modules/           edit, mouse, media, voice, brainstorm, agent, window_manager, virtual_desktop
    src/platform.rs        Platform trait — adapters implement this
    src/llm_client.rs      multi-provider streaming (Gemini, OpenAI, Anthropic, Ollama, MLX)
  adapters/
    macos/                 CGEventTap hook + CGEventPost output + AppKit FFI
    linux/                 evdev hook + uinput output
    windows/               WH_KEYBOARD_LL + SendInput
    browser/               WASM + Web APIs (experimental)
lib/
  otoji/                   voice/STT/TTS engine (submodule)
  capslockx.com/           landing site (submodule)
docs/                      docsify site, mirrored to snolab.github.io/CapsLockX
skills/clx-agent/          agent system prompt + tool docs (editable at runtime in a checkout)
```

---

## Build from source

### macOS (recommended path — always use `./build.sh`)

First-time development setup (requires Apple Command Line Tools and Rust):

```bash
./scripts/setup-mac.sh             # Install missing CMake, build, sign, and launch
./scripts/setup-mac.sh --signing   # Also create a stable local signing identity
./scripts/setup-mac.sh --no-build  # Prepare dependencies only
```

The setup script can be rerun safely. It checks the Apple and Rust toolchains,
installs CMake through Homebrew only when missing, and delegates to `build.sh`.
Use `./bin/clx` to launch when `clx` is not on your PATH. Subsequent builds:

```bash
./build.sh
```

`build.sh` signs and relaunches the app. A stable signing certificate lets
Accessibility and Screen Recording grants survive rebuilds; the identifier alone
does not. After setting up signing, grant permissions once for the new identity.

### Linux

```bash
cd rs && cargo build -p capslockx-linux --release
target/release/capslockx
```

It needs the [permission rule](./docs/installation.md#linux) for the keyboard and uinput.

### Windows

```powershell
cd rs && cargo build -p capslockx-windows --release
```

Binary: `rs/target/release/clx.exe`.

---

## Docs in your language

- 🇬🇧 **[English](./docs/README.md)** — 2.x. The [long English guide](./docs/README.en.md) is mostly about 1.x.
- 🇨🇳 **[简体中文](./docs/README.zh.md)** — 1.x
- 🇯🇵 **[日本語](./docs/README.ja.md)** — 1.x

The docs site at [snolab.github.io/CapsLockX](https://snolab.github.io/CapsLockX/) has a sidebar, search, and deeper material on architecture / agent / roadmap.

---

## Contributing

PRs welcome. Before opening one:

- Read [CONTRIBUTING.md](./CONTRIBUTING.md) for the folders, the build and the tests, and [`CLAUDE.md`](./CLAUDE.md) for the project's conventions (build, voice rules, agent language, macOS permission hazards).
- For Rust changes: run `cargo fmt` on the files that you changed, and add no new `cargo clippy` warnings.
- For UI/voice features: include a brief test plan since unit tests don't cover them.

Issues and feature requests: <https://github.com/snolab/CapsLockX/issues>.

---

## License

[GPL-3.0](./LICENSE.md) © snolab / snomiao.

The `lib/capslockx.com` landing-page submodule is MIT.

---

## Acknowledgements

- AutoHotkey, where it all started.
- [SenseVoice](https://github.com/FunAudioLLM/SenseVoice) for the local STT model.
- [Karabiner-Elements](https://karabiner-elements.pqrs.org/) and [Hammerspoon](https://www.hammerspoon.org/) for showing what's possible at the macOS HID layer.
- Everyone who hit `CapsLock` once too many times and thought *"there has to be a better use for this key."*
