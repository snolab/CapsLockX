# CapsLockX 2.0

> Hold CapsLock or Space + a key. Navigate without leaving home row, talk to your computer, let an LLM drive it for you.

CapsLockX is a cross-platform keyboard productivity layer, rewritten in Rust. Press and hold `CapsLock` or `Space` as a trigger, then a second key fires an action — vim-style cursor motion, mouse simulation, window management, virtual desktops (Windows), or voice dictation and chat (macOS).

| Platform | Status | Notes |
|---|---|---|
| **macOS** (Apple Silicon & Intel) | ✅ Available | CGEventTap + AppKit, ad-hoc signed (no paid Apple certificate yet) |
| **Windows** (10 and 11, x86_64) | ✅ Available | WH_KEYBOARD_LL + SendInput. The original AutoHotkey program is [release v1.35.0](https://github.com/snolab/CapsLockX/releases/tag/v1.35.0) |
| **Linux** (Wayland & X11, x86_64) | 🧪 Experimental | evdev + uinput. Digits, `Esc` and punctuation cannot be typed while it runs |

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

On a Mac, then start CapsLockX from the Applications folder and give it the Accessibility permission. On Linux, read [the Linux section](installation.md#linux) first.

For the stable version 2.1.0, download a file as described below. npm and Chocolatey are not usable at the moment.

### macOS

1. Run `brew install openssl@3`. The 2.1.0 files need this library from [Homebrew](https://brew.sh).
2. Download and open the `.pkg` for [Apple chips](https://github.com/snolab/CapsLockX/releases/download/v2.1.0/CapsLockX-2.1.0-macos-arm64.pkg) or [Intel chips](https://github.com/snolab/CapsLockX/releases/download/v2.1.0/CapsLockX-2.1.0-macos-x86_64.pkg). macOS blocks it at first: choose **Open Anyway** in System Settings → Privacy & Security.
3. Start CapsLockX from the Applications folder.

Grant **Accessibility** permission when prompted (System Settings → Privacy & Security → Accessibility). For voice features also grant **Microphone**.

### Windows

1. Download and open [CapsLockX-setup-windows-x86_64.exe](https://github.com/snolab/CapsLockX/releases/latest/download/CapsLockX-setup-windows-x86_64.exe). If Windows warns you, choose **More info**, then **Run anyway**.
2. Start CapsLockX from the Start menu.

### Linux (experimental)

Read [the Linux section](installation.md#linux) first. It has the download, the permission rule and the known faults.

→ [Installation](installation.md) has the reason for the warnings, the permission names of newer macOS versions, the portable zip, source builds and how to uninstall.
→ [Help](help.md) says how to stop CapsLockX, and what to do when something does not work.

---

## Hotkey map

Hold **CapsLock** _or_ **Space** as the trigger, then press an action key. Press both and let go (chord) to **lock** CLX mode until you tap either again.

**Start with CapsLock.** It waits for the second key as long as you like. Space needs it within 0.2 seconds, or it types spaces.

→ [All keys](keys.md) has a column for each system.

### Editing (right-hand cluster)

| Key | Action |
|---|---|
| `HJKL` | Cursor left / down / up / right (vim) |
| `YUIO` | Home / PageDown / PageUp / End |
| `G` | Enter |
| `T` | Delete |
| `N` / `P` | Tab / Shift+Tab |

Modifiers stack: press the trigger first, then hold `Shift` for selection, or `Option` (macOS) / `Ctrl` (Windows, Linux) for word jumps.

### Mouse (left-hand cluster)

| Key | Action |
|---|---|
| `WASD` | Move mouse (accelerated) |
| `Q` / `E` | Right / left click |
| `RF` | Scroll up / down |

### Window management

On Linux only `X` works.

| Key | Action |
|---|---|
| `Z` | Cycle windows (Shift+Z reverses) |
| `X` | Close tab (Shift = window, Ctrl+Alt = kill; on macOS Shift = tab, Ctrl+Alt = quit the app) |
| `C` | Tile / arrange (Shift = side-by-side) |
| `1`–`9` | Switch virtual desktop (Windows; macOS, not in a release yet) |

### AI features

Only on a Mac, with the app from the `.pkg` or `.zip` file.

| Key | Action |
|---|---|
| `V` | **Voice dictation** — hold to talk, tap to toggle. Needs [otoji](https://github.com/snomiao/otoji). See below. |
| `B` | **Brainstorm chat** — floating overlay with the reply of a local model. Needs [Ollama](https://ollama.com). |
| `M` | **Agent** — shows a message only for now. Use `clx agent` in a terminal. |

### Escape valve

| Key | Action |
|---|---|
| `Esc` (no trigger) | Dismiss the chat window. |

---

## Voice dictation — `Space+V`

Hold `Space+V` and talk. Release to insert a polished transcript at the cursor. This needs the separate program [otoji](https://github.com/snomiao/otoji); without it, a tap shows live subtitles only.

- **Local first**: SenseVoice + whisper.cpp run on-device. Gemini cloud is used only if you give it a key.
- **Polish chain**: short voice commands return raw text immediately; longer dictation flows through MLX (Qwen 2.5) or an LLM corrector for punctuation, capitalisation, and disfluency cleanup. Chain is user-configurable.
- **Translation modes**: optional preset for learning / interpreter / chat / conversation flows.
- **TTS**: ElevenLabs → Gemini → OpenAI → msedge-tts → native system, with automatic fallback.

→ See [voice details](README.en.md#voice-features) and the settings of otoji.

## Brainstorm chat — `Space+B`

A floating overlay panel for quick questions without context-switching to a browser. It needs [Ollama](https://ollama.com) running on your Mac; cloud keys from Preferences are not used yet. The answer is also read aloud by a cloud voice, so its text leaves your Mac. History is kept between sessions only if you tick "Keep histories".

## LLM agent — `clx agent`

Only on macOS. It needs a Gemini key in `GEMINI_API_KEY`. In 2.1.0 you must also have saved Preferences once; later versions take the key from Preferences too. `Ctrl+C` stops it.

Give the agent a task in natural language; it reads the front window (AX tree) and a small screenshot, sends both to Google Gemini, and operates your computer via the CLX command language:

```
k a              tap key 'a'
k c-c            Ctrl+C       (s=shift, c=ctrl, a=alt, w=cmd)
k "text"         type a string
m 400 300 c      move mouse to (400,300) and click
wf "Save" 3s     wait up to 3s for "Save" to appear in the AX tree
scan ID x y w h dark>N { k key }   60 Hz pixel reflex (e.g. Chrome Dino)
```

The app installs no `clx` command, so use `/Applications/CapsLockX.app/Contents/MacOS/clx` instead of `clx`:

```bash
clx agent --tree                  # dump the frontmost app's accessibility tree
clx agent --prompt "open notes and write today's date"
clx dino                          # auto-play Chrome Dino with the pixel-scan reflex
```

→ Full reference: [`docs/agent`](agent/) and the system prompt at [`skills/clx-agent/SKILL.md`](https://github.com/snolab/CapsLockX/blob/main/skills/clx-agent/SKILL.md).

---

## Why "CapsLockX"?

`CapsLock` is the largest key on every keyboard, in the most ergonomic position, and almost nobody uses it for its intended purpose. CapsLockX repurposes it (and `Space`) as a chord trigger, the way `Cmd`/`Ctrl` are used for system shortcuts — but for productivity actions you actually run dozens of times per minute.

The 1.x branch was an AutoHotkey script (Windows only). 2.0 is a ground-up Rust rewrite with a platform-agnostic core (`rs/core`) and per-OS adapters (`rs/adapters/{macos,linux,windows,browser}`). The Rust core also enables features the AHK version couldn't reach: voice STT, an LLM agent, and accurate physics-based mouse acceleration.

---

## Status & roadmap

CapsLockX 2.0 is in active development. macOS and Windows are available. Only macOS has voice, chat and the agent, only Windows has virtual desktops until the next release. Linux is experimental.

→ [Detailed roadmap & status table](Roadmap.md)
→ [Core trigger behaviors spec (2026-05-15)](2026-05-15-core-behaviors.html)

---

## Repository

- **GitHub**: <https://github.com/snolab/CapsLockX>
- **Releases**: <https://github.com/snolab/CapsLockX/releases>
- **License**: GPL-3.0
- **Privacy**: [what is stored and what is sent](privacy.md)

Other languages, about 1.x: [简体中文](README.zh.md) · [日本語](README.ja.md) · [English](README.en.md)
