## NEXT

- [ ] otoji-tray: extract `objc-helpers.rs` shared with CLX `tray.rs` (~150 lines duplicated)
- [ ] CLX↔otoji-tray state channel: drop CLX's own tray, otoji-tray reflects CLX mode/PTT via state file

## Parked from the input-path work (2026-09-27)

Two things are deliberately switched off. Each is a real protection or
improvement that was disabled because the version that shipped was worse than the
problem it solved — so the note is here rather than in a commit nobody re-reads.

- [ ] **Hook watchdog: replacement is off** (`REPLACE_ON_SUSPICION = false`,
  `rs/adapters/windows/src/hook.rs`). Detection and logging stay on. So Windows
  silently dropping the hook past `LowLevelHooksTimeout` is unprotected again.
  - Why it is off: the inference was wrong. It concluded "hook is dead" from raw
    input advancing while the hook's call count did not — but raw input receives
    keyboard events the hook is legitimately never called for (higher-integrity
    foreground window, a game taking raw input). It fired every few minutes during
    normal use, replaced a live hook 19 times, and each replacement is a global
    hook torn down and reinstalled, felt as a 1 s input freeze. Reported as "why
    does my pc lag 1s every 3mins".
  - What it needs before flipping back on: stop inferring death from silence.
    Suspect from the counters, then **confirm with a positive liveness probe** —
    inject a tagged event and check the callback fires within ~100 ms — and only
    replace if it genuinely does not. Also `PostThreadMessageW(tid, WM_NULL, …)`
    on a superseded thread so it wakes, sees the generation change and exits;
    without that each abandoned thread parks in `GetMessageW` for ever and the
    process climbed 17 → 29 threads.
  - The branch `beta` (not merged on 2026-12-25) has a supervisor that does this.

- [ ] **Injector thread is off** (`CLX_INJECT_THREAD=1` to enable,
  `rs/adapters/windows/src/output.rs`). So injection still happens inside the
  keyboard hook callback, which is the documented hazard that froze clx after
  nineteen hours on a CLX-mode left click (`SendInput` from inside the callback,
  while the raw input thread is waiting for that callback to return).
  - The thread itself works — instrumented, every batch reports `sent N/N`. The
    first version was created *lazily*, inside the hook callback, and wedged clx on
    the first Space press; it is created at the start now. It was then blamed for a
    Space that was never typed, but that Space got lost in the engine
    (`release_missed_key`), which is repaired. What is missing is time in a beta
    with the thread on.
  - Whoever turns it on: `scripts/clx-smoke.ps1` test 3 is the guard. It checks a
    Space tap still injects its replacement, which is the failure that cost a
    working space bar twice.

- [ ] **macOS `clx plugin` is untested** (`rs/adapters/macos/src/main.rs`). It builds,
  but nobody has run a plugin on a Mac yet.

- [ ] **A user's own key binding cannot fire.** `bindings.clx` accepts a key
  (`p  script …`), but the built-in keys win and take every key that can be bound,
  on Windows all except `v`. `;` has no `KeyCode`. Decide whether a user binding may
  replace a built-in one. Typed triggers (`#dpw#`) work, but only while Shift stays
  down from the first `#` to the last, because the key-down of Shift clears the
  buffer (`rs/adapters/windows/src/typed_text.rs`). Only the Windows adapter loads
  the file.

## Findings parked during the CLX+Z runaway investigation (2026-09-22)

Each of these was confirmed while chasing the CLX+Z runaway but is a separate
concern.

- [ ] **Note for anyone writing a "deliberately hung window" test fixture:
  `Start-Sleep` will not do it.** PowerShell runs STA so WinForms can work, and
  an STA thread keeps pumping messages during its blocking waits — so a window
  that looks asleep is still answering, `IsHungAppWindow` stays false, and
  Windows never raises a Ghost. Poking it harder does not help; it really is
  responding. Use `[System.Threading.Thread]::Sleep()`, which blocks the thread
  outright. Second requirement: something must actually try to talk to the
  window, or Windows never notices it is dead — `scripts/make-ghost-window.ps1` spawns
  a helper that sends `WM_NULL` once a second for exactly that reason.

- [ ] **Quit and Restart in the Windows tray menu leave by the wrong exit.** They
  call `app.exit(0)`, which ends in `std::process::exit`. That stops every other
  thread, wherever it is, and can deadlock: the process hangs half dead and keeps
  its keyboard hook until a reboot. Every other way out uses `main::hard_exit`
  (`TerminateProcess` on ourselves), which has no such problem. An AHK child that
  clx started also keeps running.

- [ ] **`CLX_EXTRA_INFO` is trivially spoofable.** It is a plain constant
  `0x434C5800` = `"CLX\0"` (`output.rs`), and the hook's self-injection test
  is `injected && dwExtraInfo == CLX_EXTRA_INFO` (`hook.rs`). Any process
  can tag input with it and make clx blind to those keys. Windows already
  provides `LLKHF_LOWER_IL_INJECTED (0x02)` alongside `LLKHF_INJECTED (0x10)`;
  checking it would catch injection from lower-integrity processes. Low severity
  for a local keyboard tool, but free to harden.

- [ ] **`Platform::system_key_repeat_ms` is unimplemented on Windows** (trait
  default returns `None`). Wants `SystemParametersInfo` with
  `SPI_GETKEYBOARDDELAY` / `SPI_GETKEYBOARDSPEED`. Until then a held Space repeats
  every 33 ms on Windows, whatever the user has set.

- [ ] **`MAX_STEPS_IN_FLIGHT = 2` drops rapid separate desktop presses.**
  `vd_api::post` coalesces desktop steps to bound a queue that the runaway used
  to bury. Deliberate for now, but it means four quick presses do not reliably
  travel four desktops. If release detection is genuinely fixed the backlog
  becomes unreachable, and the cap may be droppable entirely rather than tuned.

- [ ] **`%TEMP%\capslockx_vd.log` has no rotation.** It reached 6.4 MB during
  the runaway (9,640 × `CoCreateInstance FAILED` + `manager call failed –
  re-acquiring` in one session, since fixed with a 500 ms backoff). The hook log
  is `CLX_DEBUG`-gated so it only grows when asked; the vd log is not.

---

### 发展路线 🛰️ RoadMap

CapsLockX 的核心理念是：简化系统操作逻辑，提升操作效率，且不与原有习惯键位冲突。

1. [x] 按 CapsLockX + - 键显示对应帮助（目前的显示样式相当草率）
2. [ ] i18n （eh 这个真得有）
3. [ ] 自动更新（虽然 git pull 一下也不是不行）
4. [ ] 初次使用上手教程（这个现在有点简陋……）
5. [ ] 插件管理器（虽然文件系统也可以搞定）
6. [ ] 自动配置同步功能（虽然一般来说扔 onedrive 就够）
7. [ ] 易用的选项配置的 UI 界面（虽然改 ini 也不是什么难事）
8. [ ] 执行外部代码（Python、Nodejs、外部 AHK、Bash、……）（虽然写个脚本 run 一下也并不算麻烦）

---

## Rust Port

### FEAT: Voice Input (CLX+V) — Streaming Speech-to-Text
**Plan:** [plan/voice-input/README.md](plan/voice-input/README.md) | [plan/voice-input/TODO.md](plan/voice-input/TODO.md)
- CLX+V click = toggle continuous listening; CLX+V hold = listen while held
- VAD splits audio into utterances, sends chunks to server incrementally
- 3-stage streaming pipeline: local Whisper (fast draft) → server Whisper (refined) → LLM typo-fix (polished)
- Text typed at cursor, each stage replaces previous in-place
- Server: new endpoint on brainstorm.snomiao.com combining Whisper + LLM
- Client: `cpal` for cross-platform audio, `webrtc-vad` for voice detection
- Phases: hotkey → audio capture → VAD → server endpoint → HTTP client → local Whisper (optional)

### BUG: macOS mouse drag doesn't move windows in realtime
**Problem:** Space+E (left click hold) + WASD to drag a window only moves the window when E is released, instead of moving it continuously like a trackpad drag.
**Cause:** `mouse_move` sends `CGEventType::MouseMoved` but while a button is held, macOS expects `CGEventType::LeftMouseDragged` events instead. Need to track button state and switch event type accordingly.
