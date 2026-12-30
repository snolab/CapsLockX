# CapsLockX Roadmap

Three lists: what works now, what comes next, and what may come one day. Checked against the code on 2026-12-25. There are no fixed dates.

[Keys](keys.md) lists the keys and the systems they work on. [TODO.md](https://github.com/snolab/CapsLockX/blob/main/TODO.md) has the open technical work.

## Works now

Version 2.1.2 (2026-12-30) is the newest stable release for Windows, macOS and Linux. "2.2 beta" means the pre-releases since 2026-12-18, which have files for macOS since 2.2.0-beta.4.

| Area | What works | Where |
|---|---|---|
| **Triggers** | CapsLock and Space; Insert, ScrollLock and right Alt can be switched on | all |
| | Movement that speeds up smoothly while you hold the key | all |
| | Both triggers together: F1 to F12, and the lock for CLX mode | all |
| **Editing** | Cursor `HJKL`, pages and lines `YUIO`, Tab `NP`, Enter `G`, Delete `T`; Shift, Ctrl and Alt can be added | all |
| **Mouse** | Move `WASD`, click `QE`, scroll `RF`, sideways with Shift; the pointer stays on the screen | all, but scrolling is too fast on Linux |
| | Middle click with `R` and `F` together | macOS, Linux |
| **Windows** | Next window `Z`, arrange `C`, close `X` | Windows, macOS; on Linux only `X`, which closes the tab |
| | Go to virtual desktop 1 to 10, move a window there | Windows; macOS, not in a release yet |
| **Media** | Volume, play and pause, next and previous track | Windows, Linux |
| **The program** | Preferences window, tray icon, start at login, saved settings | Windows, macOS |
| | Switch the system between light and dark | macOS |
| | Setup window for the permissions | macOS, 2.2 beta |
| **Voice** | `V` with the separate program [otoji](https://github.com/snomiao/otoji), subtitles on the screen, voice notes | macOS app |
| **Chat** | `B`: questions to a local model through [Ollama](https://ollama.com), with history, web search, a calculator (Woxi) and JavaScript; the answer is read aloud | macOS app |
| **Agent** | `clx agent`: reads the window, asks Google Gemini, presses keys and moves the mouse | macOS app |
| **Extensions** | `clx plugin <program>`: a program prints commands, CapsLockX performs them | Windows, 2.2 beta; macOS in the code, not tried yet |
| | `.js` scripts, and typed triggers such as `#dpw#` | Windows, 2.2 beta |
| | Calculate the selected text with `=` and `-` | Windows and macOS, 2.2 beta |
| | `clx-do`: scripts and AI agents find, click and type by the names on the screen, after you have allowed it, see the [manual](https://capslockx.com/clx-lang/) | Windows and macOS, 2.2 beta; on Linux only keys and text, not in a release yet |

What is not finished in these parts:

- **Linux:** up to 2.2.0-beta.8, digits, `Esc` and punctuation keys cannot be typed while CapsLockX runs. That is repaired in the code, but not in a release yet. There is no Preferences window, no tray icon and no window keys.
- **Own key bindings:** the built-in keys win, and they use nearly every key, so your own binding for a key does not fire. Typed triggers work, if Shift stays down from the first `#` to the last.
- **Agent key `M`:** it only shows a message. The command `clx agent` works.
- **Chat:** keys for cloud models can be saved, but the chat does not use them.
- **Browser version:** the WebAssembly build has been broken since 2026-03.

## Next

- [ ] A 2.2 release with files for macOS too
- [ ] Repair the browser version and test it on every change
- [ ] Own key bindings that can replace a built-in key, on every system
- [ ] Windows: bring back a lost keyboard hook without false alarms
- [ ] macOS: a real drag while the mouse button is held (`E` with `WASD`)
- [ ] Media keys on macOS, middle click on Windows
- [ ] Window keys and virtual desktops on Linux
- [ ] Cloud models in the chat
- [ ] Voice input outside CapsLockX: the voice code moves to [otoji](https://github.com/snomiao/otoji), and `V` only starts it ([#159](https://github.com/snolab/CapsLockX/pull/159))
- [ ] A voice task for the agent key `M`

## Maybe

Ideas without a decision. Older ones are kept here so that they are not lost.

Chat and agent:

- [ ] Screenshots and images as input for the chat (the screenshot tool exists, but the model does not see the picture)
- [ ] Change the model in the middle of a conversation
- [ ] Speech to text with the Gemini Live API (WebSocket)
- [ ] Spoken commands, for example "open browser" or "switch to terminal"
- [ ] Ollama on Macs with the M5 Max chip (Metal shader problem)

Windows and overlays:

- [ ] A grip to resize the overlay, and an overlay that fits its text
- [ ] Keep a window on top with a key (the code for it exists on Windows, no key uses it)
- [ ] PinchZoom, a module of the 1.x version

Extensions and settings:

- [ ] A store for scripts, see the [design note](https://capslockx.com/lab/script-store/)
- [ ] The `.clx` language for key patterns, see the [playground](https://capslockx.com/lab/clx-lang/)
- [ ] The same settings and history on all your devices
- [ ] LaptopKeyboardFix, a module of the 1.x version for laptop keyboards

Other systems:

- [ ] [Android](android-adapter.md) (AccessibilityService)
- [ ] [iOS](ios-adapter.md), if it is possible at all

## Build

The commands for each system are in [rs/README.md](https://github.com/snolab/CapsLockX/blob/main/rs/README.md).

## More for developers

- [Window Cycle Stability](dev/window-cycle-stability.md)
- [Dual-Track STT Architecture](dev/dual-track-stt.md)
- [Agent Tool Test Matrix](dev/agent-test-matrix.md)
- [Desktops (Spaces) on a Mac](dev/macos-desktops.md)
- [When the keys do nothing on a Mac](dev/macos-accessibility-recovery.md)
