# CapsLockX – Claude Instructions

## Project Overview
CapsLockX 2.0 — keyboard productivity tool, and `clx-do` for scripts and AI agents, rewritten in Rust.
Uses CapsLock and Space as trigger keys for hotkey combos (hold trigger + press action key).
macOS adapter uses CGEventTap for keyboard hook + CGEventPost for input injection.

## Architecture
```
rs/
  core/                    — platform-agnostic engine + modules
    src/engine.rs          — main key event router (trigger detection, bypass logic)
    src/modules/
      edit.rs              — Space+HJKL cursor, Space+YUIO page nav, Space+G enter, Space+T delete
      mouse.rs             — Space+WASD mouse movement (AccModel physics)
      media.rs             — media keys
      voice.rs             — Space+V voice input (STT by the subprocess otoji)
      voice_setup.rs       — offers to install otoji when it is missing
      brainstorm.rs        — Space+B LLM chat (streams to overlay)
      agent.rs             — Space+M calls the user's own agent, or shows how to connect one
      window_manager.rs    — Space+Z window cycle, Space+X close, Space+C tile
      virtual_desktop.rs   — Space+1-9, 0 virtual desktops
    src/platform.rs        — Platform trait (key_tap, mouse_move, etc.)
    src/llm_client.rs      — multi-provider LLM streaming (Gemini, OpenAI, Anthropic, Ollama)
    src/calls.rs           — the agents that listen for Space+M
    src/control.rs         — answers clx-do; access.rs has what the user allows
  ipc/                     — clx-do: client, language, help and the guide for agents
  adapters/macos/
    src/main.rs            — entry point, subcommand routing
    src/hook.rs            — CGEventTap keyboard hook
    src/output.rs          — CGEventPost input injection + AX window management
    src/bin/clx-prompt.rs  — subprocess prompt dialog (no CGEventTap interference)
    src/agents.rs          — the window that shows how to connect an agent
    src/screen_read.rs     — controls, texts and pictures of the front window
    src/brainstorm_overlay.rs — floating overlay panel for brainstorm output
    src/voice_overlay.rs   — voice STT overlay
    src/tray.rs            — menu bar tray icon
    src/config_store.rs    — preferences persistence
    src/prefs.rs           — preferences GUI
docs/agent/               — old design notes for an agent of clx itself, which is gone
```

## Hotkey Map (hold CapsLock or Space as trigger)
| Key | Action | Module |
|-----|--------|--------|
| HJKL | Cursor movement (vim-style) | edit.rs |
| Y U I O | Home, PgDn, PgUp, End | edit.rs |
| G | Enter | edit.rs |
| T | Delete | edit.rs |
| N/P | Tab / Shift+Tab | edit.rs |
| WASD | Mouse movement | mouse.rs |
| V | Voice input (hold=listen, tap=toggle) | voice.rs |
| B | Brainstorm AI chat | brainstorm.rs |
| M | Call the user's own agent (`clx-do --listen`), or show how to connect one (Shift = always that) | agent.rs |
| Z | Window cycle (Shift+Z = reverse) | window_manager.rs |
| X | Close tab (Shift=window, Ctrl+Alt=kill) | window_manager.rs |
| C | Tile windows (Shift=side-by-side) | window_manager.rs |
| 1-9, 0 | Switch virtual desktop (Shift = take the window along) | virtual_desktop.rs |
| ESC | Dismiss overlays (bare, no trigger needed) | engine.rs |
| Ctrl+Cmd+Shift+T | Toggle system Dark Mode (global, no trigger needed) | engine.rs → dark_mode.rs |
| Ctrl+Alt+Shift ×2 | Send focused window to back — escape full-screen RDP/VM (global, no trigger needed) | engine.rs → rdp_escape.rs |

**Chord layer** — hold *both* triggers (CapsLock **and** Space) and the number
row becomes function keys: `1`-`0`, `-`, `=` emit F1-F12 (`fn_row.rs`). On Windows
and Linux held modifiers decorate them, so CapsLock+Space+Alt+`4` is a real Alt+F4.
A single trigger keeps the virtual-desktop bindings above. The chord also toggles CLX
lock, which latches when both triggers come *up*, even after an F-key.

## Build (macOS)
Use `./build.sh`: it builds, copies, code-signs and restarts clx. It signs with the
local certificate "CapsLockX Dev" if there is one (`./scripts/setup-mac.sh --signing`
makes it), and Accessibility and Screen Recording then survive a rebuild. Without it
the signature is ad hoc, and a rebuild that changes the binary can lose both grants.
```bash
./build.sh
```

After building, clx auto-deduplicates (kills old instance on startup).
Launch: `clx` (forks to background) or `clx -f` (foreground).

## Build (Windows)
```
cargo build -p capslockx-windows -p clx-ipc --release
```
Binary: `rs/target/release/clx.exe`

## After fixing bugs / building
**Always rebuild and relaunch after code changes — without being asked.**
```bash
./build.sh   # also restarts clx
```

**Do NOT commit or push without explicit user approval.**
After building, test the feature locally, report findings, and wait.
Only commit when the user says "commit". Only push when the user says "push".
Never chain implement → build → commit → push in one shot.

## Voice Module Rules
- **clx never loads a speech model itself.** otoji does the STT, as a program of its own. When it is missing, V offers to install it (`voice_setup.rs`); there is no fallback engine in clx.
- Do not suppress or gate mic STT, even if system audio is playing. The user wants to see the transcription of both at the same time, but otoji can only hear the mic so far, so since 2.1.1 there is no system audio track.
- Echo/bleed in the mic track is acceptable; do not add energy gates, mic suppression, or silence-feeding to VAD when sys audio is active.
- otoji writes down and keeps only what is said while V is held or the live subtitles are on. Otherwise it is in standby (`STANDBY`/`RESUME` in `voice.rs`), so that nothing else that the microphone hears ends up on the disk.
- **The microphone belongs to otoji, not clx.** `otoji listen` opens the input device itself (`rs/core/src/modules/voice_otoji.rs`). macOS then asks in the name of clx, because clx has started otoji, and takes the text from `NSMicrophoneUsageDescription` in the Info.plist of clx: without it, macOS ends otoji. clx must NOT request mic permission — do not re-add a `check_and_request_mic_permission`-style call in `main.rs`. clx only *reads* the mic mode (query-only `active_microphone_mode()` in `mic_mode.rs`) for the tray label / Voice Isolation tip; that opens nothing and needs no grant.

## STT polish chain
Default: `min-chars:15,min-duration:5s,mlx:qwen2.5-3b,llm-corrector,raw`. The two leading pseudo-stages short-circuit the chain (return raw text immediately) on short voice commands, where LLM polish makes CER about 6× worse — see [`lib/otoji/docs/2026-05-14-polish-bench.md`](lib/otoji/docs/2026-05-14-polish-bench.md). Long dictation still flows through MLX/llm-corrector. The chain is a setting of otoji (`stt_polish_chain`), to be changed in its settings panel. Existing user configs are auto-migrated on load (`lib/otoji/src/config.rs::apply_migrations`).

## Privacy: never use user's real prompts as examples
When writing few-shot examples or documentation for LLM prompts (polish, translate, agent system prompts, `lib/otoji/src/polish.rs`, `rs/ipc/src/skill.md`, etc.), do not copy phrases from the user's voice logs, chat messages, transcripts, or `tmp/clx-watchdog.log`. Always synthesize generic, unrelated examples (e.g. `kafka`, `npm run`, `下雨了`, `water bottle`).

Why: the user speaks personal, work-in-progress content through the mic. Anything embedded in a committed system prompt (a) ships to the cloud LLM on every subsequent call, and (b) lives in git history forever. This rule is a hard requirement — violating it is a privacy regression even when the example "seems harmless."

Rule of thumb: if you can find the candidate example string by grepping `tmp/` or scrolling the conversation, it is forbidden. Invent a new one.

## Key Design Decisions

### macOS Permission Hazard
Confirm permission before calling AX or CG APIs directly.
- `AXUIElementCopyAttributeValue` → hangs in kernel (UE) without Accessibility permission
- `CGWindowListCreateImage` → hangs without Screen Recording permission
- UE processes cannot be killed (even kill -9), only cleared by reboot
- **Solution**: ask `permission::may_control` before an AX call, or let osascript make it (`voice_ptt.rs`), and leave pictures to the helper `clx-ocr`

### Agents
clx has no agent of its own. An agent of the user, such as Claude Code or Codex, works with `clx-do`:
- `clx-do --skill` — the guide for it, from `rs/ipc/src/skill.md`
- `clx-do --listen "name"` — prints a line each time the user presses CLX+M (`rs/core/src/calls.rs`)
- `clx-do --json -` — a line in, a JSON object out
- What it may do is for the user to turn on (`rs/core/src/access.rs`). All of it is off at first.

### The clx language
```
k a          tap key 'a'
k c-c        Ctrl+C (c=ctrl, s=shift, a=alt, w=cmd)
k w-p        Cmd+P (macOS)
k "text"     type string (\n \t \" \\ escapes)
m 400 300    move mouse absolute
w 200ms      only pause
find                                what is in the front window
click button "Save" 5s              by its name, as soon as it is there
fill inputbox "Search" with "tea"   replace what is in a field
wait text "Saved*" 10s              for a condition
capture to "a.png"                  a picture of the front window
```
All of it: `clx-do --help`, <https://capslockx.com/clx-lang/>, `docs/dev/clx-do.md`.

### Bypass Logic (engine.rs)
Space pressed while any modifier is held bypasses CLX mode and goes to the OS:
- Shift+Space → IME switching
- Ctrl+Space → IME switching (like AHK)
- Cmd+Space → Spotlight

## No Claude Artifacts
Never publish lab pages, reports, or any HTML from this repo as a Claude Artifact (the `Artifact` tool), and never suggest it. Lab pages are viewed from the local server (`bun lab/serve.ts` → http://localhost:4550/lab/, or via portless at https://capslockx.localhost/lab/) or from the published site (capslockx.com/lab, deployed from `main`). Content lives in git only.
