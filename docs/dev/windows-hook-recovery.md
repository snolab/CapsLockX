# Windows hook stops responding: 2026-11-20

## Incident

CapsLockX stopped responding again. The existing process (PID 18624, started
2026-11-10) reported `Responding=False`. Its hook log repeatedly reported physical
key events without callbacks, followed by `replacement disabled` / `observing only`.
A graceful `clx quit` followed by a fresh launch restored operation; the user
confirmed it worked. The new process was responsive.

The original callback stall/removal trigger is not established. Counter divergence
alone cannot prove removal: integrity boundaries and other input consumers can
also cause it. This fix addresses the missing recovery path, not a proven cause
of the initial stall.

The pre-restart log was saved locally in `tmp/hook-incident-2026-11-20.log`.
Keep that raw log local; it is not needed in a public issue.

## Why recovery stayed disabled

The previous raw-input/callback comparison could replace healthy hooks. Old
threads then remained in `GetMessageW` indefinitely because removing a hook does
not wake its message pump. Recovery had therefore been disabled entirely.

## Fix

- Raw events without callbacks request a probe, never immediate replacement.
- A dedicated supervisor injects a tagged `VK_NONAME` key-up. The current hook
  acknowledges and consumes it before engine dispatch, text observation or other
  hooks. There is no character or held-key state if an absent hook cannot consume it.
- Only two successfully delivered, unacknowledged probes permit replacement.
  Blocked `SendInput` and inaccessible input desktops are inconclusive.
- Attempts are spaced by at least ten seconds; idle sessions do not inject probes.
- The supervisor is independent of UI, engine, physics ticker and output workers.
- Hook threads wake periodically and retire when superseded. Stale generations
  cannot acknowledge probes or dispatch new events into the engine.
- Installation, retirement and the replacement's probe result are logged even
  with per-key debug logging disabled.

## Validation

Completed on 2026-11-20:

- Four hook-health regression tests passed under the Windows release test build.
- The full `capslockx-windows` release build succeeded (pre-existing warnings).
- Deployed `clx.exe` matched the release output by SHA-256.
- Live fault injection passed: generation 1 was removed, two delivered probes
  went unanswered, generation 2 installed and acknowledged its verification
  probe, and generation 1 logged retirement.
- The smoke test then gracefully quit and relaunched normally without the
  fault-injection environment variable.


Unit tests cover idle sessions, sparse physical input, callback progress clearing
suspicion, and all combinations of successful/blocked/unanswered probe results.
The live recovery smoke test deliberately removes the hook using
`CLX_TEST_DROP_HOOK_MS`, requests a probe without requiring user typing, and checks
replacement acknowledgement and retirement of the old thread. It restores a
normal launch without the test environment variable afterward.

Run from the repository root after building and deploying:

```powershell
cargo test --offline -p capslockx-windows hook_health --manifest-path rs/Cargo.toml --release
powershell -NoProfile -File scripts/test-windows-hook-recovery.ps1
```

A foreign hook swallowing both probes can still cause a replacement; the cooldown
limits repeated attempts. A callback permanently holding an engine lock, an
unresponsive Windows input subsystem, or failed hook registration may still need
a process restart. A successful probe proves callback delivery, not every engine
operation. Keep these separate from the removed-hook case exercised here.

References:
- [Microsoft: LowLevelKeyboardProc](https://learn.microsoft.com/en-us/windows/win32/winmsg/lowlevelkeyboardproc)
- [Microsoft: SendInput and UIPI](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-sendinput)

## Follow-up: replacement churn under UIPI (2026-12-19)

The supervisor replaced a healthy hook ~98 times in a row. While an elevated
window has focus and clx is not elevated, UIPI hides the keystrokes from the LL
hook (raw input still counts them) and silently drops the `SendInput` probe while
`SendInput` still reports success. That is indistinguishable from a removed hook,
so every probe pair "failed" and every replacement was itself replaced ~10 s
later. Now:

- An elevated foreground (or one whose token cannot be read) makes probes
  inconclusive, and raw-input counts seen meanwhile are absorbed.
- Consecutive replacements back off exponentially, up to 10 minutes.
- The hook holds `INPUT_STATE` only for bookkeeping (bounded spin, never across
  `on_key_event`), so a callback stuck in the engine cannot wedge each new
  generation. Reconcile decides under the lock and acts after dropping it.
- Only the supervisor writes `HOOK_GENERATION`; a late install unhooks itself
  instead of rolling the generation back.

Note for testing: with `request_admin` on, clx runs elevated, and a non-elevated
`clx quit` / `build.ps1` / this test script cannot reach it (the quit event is not
openable across integrity levels). Run them elevated, or turn the option off.
