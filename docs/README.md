# CapsLockX 2.0

> Hold CapsLock or Space + a key. Navigate without leaving home row, talk to your computer, let an LLM drive it for you.

CapsLockX is a cross-platform keyboard productivity layer, rewritten in Rust. Press and hold `CapsLock` or `Space` as a trigger, then a second key fires an action — vim-style cursor motion, mouse simulation, window management, virtual desktops (Windows), or voice dictation and chat (macOS).

| Platform | Status | Notes |
|---|---|---|
| **macOS** (Apple Silicon & Intel) | ✅ Available | CGEventTap + AppKit, ad-hoc signed (no paid Apple certificate yet) |
| **Windows** (10 and 11, x86_64) | ✅ Available | WH_KEYBOARD_LL + SendInput. The original AutoHotkey program is [release v1.35.0](https://github.com/snolab/CapsLockX/releases/tag/v1.35.0) |
| **Linux** (Wayland & X11, x86_64) | 🧪 Experimental | evdev + uinput. Up to 2.2.0-beta.8 digits, `Esc` and punctuation cannot be typed while it runs |

---

## Quick start

One line in a terminal installs the newest version, pre-releases included:

```bash
# macOS and Linux
curl -fsSL https://raw.githubusercontent.com/snolab/CapsLockX/beta/scripts/install.sh | bash
```

```powershell
# Windows, in PowerShell
irm https://raw.githubusercontent.com/snolab/CapsLockX/beta/scripts/install.ps1 | iex
```

On a Mac, then start CapsLockX from the Applications folder and give it the Accessibility permission. On Linux, read [the Linux section](installation.md#linux) first.

For the stable version 2.1.2, download a file as described below. npm and Chocolatey are not usable at the moment.

### macOS

1. Download and open the `.pkg` for [Apple chips](https://github.com/snolab/CapsLockX/releases/download/v2.1.2/CapsLockX-2.1.2-macos-arm64.pkg) or [Intel chips](https://github.com/snolab/CapsLockX/releases/download/v2.1.2/CapsLockX-2.1.2-macos-x86_64.pkg). macOS blocks it at first: choose **Open Anyway** in System Settings → Privacy & Security.
2. Start CapsLockX from the Applications folder.

Grant **Accessibility** permission when prompted (System Settings → Privacy & Security → Accessibility). `Space+V` also needs **Microphone**: macOS asks when you speak for the first time.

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

`V` and `B` work only on a Mac, with the app from the `.pkg` or `.zip` file.

| Key | Action |
|---|---|
| `V` | **Voice dictation** — hold to talk, tap for live subtitles. See below. |
| `B` | **Brainstorm chat** — floating overlay with the reply of a local model. Needs [Ollama](https://ollama.com). |
| `M` | **Your own agent** — calls it, or shows how to connect one. On macOS and Windows, not in a release yet. See below. |

### Escape valve

| Key | Action |
|---|---|
| `Esc` (no trigger) | Dismiss the chat window. |

---

## Voice dictation: `Space+V`

Hold `Space+V` and talk: the words are typed at the cursor. Tap it for live subtitles of what you say, until the next tap. Tap it twice to type without holding the key, until the next tap.

- **On your Mac**: [otoji](https://github.com/snomiao/otoji), a free program of its own, recognizes the speech. If you do not have it, the first `Space+V` offers to install it, a download of about 180 MB.
- **Only when you speak**: CapsLockX loads no speech model itself. otoji starts with the first `Space+V` and ends 30 seconds after the last use, and the microphone closes with it. In these 30 seconds it writes nothing down, except for up to 4 seconds after live subtitles.
- **Cloud**: only if you give otoji a key. [Privacy](privacy.md) says what is sent then.

## Brainstorm chat: `Space+B`

A floating overlay panel for quick questions without context-switching to a browser. It needs [Ollama](https://ollama.com) running on your Mac; cloud keys from Preferences are not used yet. The answer is also read aloud by a cloud voice, so its text leaves your Mac. History is kept between sessions only if you tick "Keep histories".

## Your own agent: `Space+M`

CapsLockX has no AI agent of its own. It works together with yours: Claude Code, Codex, or any other that can run commands. On macOS and Windows, not in a release yet: up to 2.2.0-beta.8 the key shows a message only.

1. Press `Space+M`, copy the text that you see, and paste it into your agent.
2. Tick what it may do: type and click, read the front window, take pictures of it. Nothing is allowed at first, and the icon has an orange dot while something is.
3. While the agent waits for it, `Space+M` calls it to what you have in front of you. When it no longer does, the window comes again. With Shift it always does.

The agent uses the command `clx-do`, and your own scripts can too:

```bash
clx-do 'open app "Tea Shop"' find                              # what is in its window
clx-do 'open app "Tea Shop"' 'click button "Save" timeout 5s'  # by the names on the screen
clx-do 'open app "Tea Shop"' 'capture to "window.png"'         # a picture of it
clx-do --listen "my script"                                    # prints a line for each Space+M
```

If your terminal does not find `clx-do`, [this](installation.md#the-commands-clx-and-clx-do) helps.

→ [The manual](https://capslockx.com/clx-lang/) has examples that run in the page, and [one page](clx-lang/language.md) defines the whole language. [Privacy](privacy.md) says who gets to see what.

---

## Why "CapsLockX"?

`CapsLock` is the largest key on every keyboard, in the most ergonomic position, and almost nobody uses it for its intended purpose. CapsLockX repurposes it (and `Space`) as a chord trigger, the way `Cmd`/`Ctrl` are used for system shortcuts — but for productivity actions you actually run dozens of times per minute.

The 1.x branch was an AutoHotkey script (Windows only). 2.0 is a ground-up Rust rewrite with a platform-agnostic core (`rs/core`) and per-OS adapters (`rs/adapters/{macos,linux,windows,browser}`). The Rust core also enables features the AHK version couldn't reach: voice STT, a way for scripts and AI agents to use the screen by the names on it, and accurate physics-based mouse acceleration.

---

## Status & roadmap

CapsLockX 2.0 is in active development. macOS and Windows are available. Only macOS has voice and chat, only Windows has virtual desktops until the next release. Linux is experimental.

→ [Detailed roadmap & status table](Roadmap.md)
→ [Core trigger behaviors spec (2026-05-15)](2026-05-15-core-behaviors.html)

---

## Repository

- **GitHub**: <https://github.com/snolab/CapsLockX>
- **Releases**: <https://github.com/snolab/CapsLockX/releases>
- **License**: GPL-3.0
- **Privacy**: [what is stored and what is sent](privacy.md)

Other languages, about 1.x: [简体中文](README.zh.md) · [日本語](README.ja.md) · [English](README.en.md)
