# Modifier+Space Bypass on macOS

## Problem

CapsLockX uses Space as a trigger key. When Space is pressed, the CGEventTap intercepts it and enters "FN mode" instead of passing it to the OS. This breaks system shortcuts like:

- **Cmd+Space** — Spotlight / input method switcher
- **Shift+Space** — input method switching (CJK)
- **Ctrl+Space** — input method switching
- **Alt+Space** — window menu (Windows)
- **Win+Space** — input language switcher (Windows)

## Solution: Four-layer bypass

### Layer 1: Detect modifier+Space in `clx_dn`

When Space is pressed as a trigger key, `clx_dn()` checks if any modifier (Shift, Ctrl, Alt, Cmd/Win) is currently held by inspecting `held_keys`. If so, it returns `true` (bypass) instead of entering FN mode.

```rust
let bypass = if code == KeyCode::Space {
    modifier_held
} else {
    non_modifier_held
};
```

The rule is only for Space. CapsLock starts FN mode even with a modifier, and is passed through only while a normal key is held. If CapsLock is already held when Space goes down, it is the chord of both triggers and not a shortcut.

### Layer 2: Take the modifiers from the event (macOS-specific)

`held_keys` alone can be wrong in both directions:

- **A modifier is missing.** In a fast Cmd+Space the `FlagsChanged` key-up event for Cmd can arrive *before* the Space key-down event.
- **A modifier stays.** The hook does not see every release. Space then stays a normal Space until that key is pressed again.

macOS stamps every event with the modifiers that belong to it. So on every KeyDown the hook makes the held modifiers equal to those flags, in both directions:

```rust
// In hook.rs, before calling ENGINE.on_key_event():
if pressed {
    ENGINE.sync_modifiers(modifiers(event.get_flags()));
}
```

These flags do not say left or right. Real keys also carry a bit for the side, but events from programs may not. If a key of that kind is already held, it stays the one that is held.

Up to 2.2.0-beta.4 the hook only added modifiers, and always the left key. Two things went wrong:

- The release of the right Shift left the left one behind, so one capital letter typed with the right Shift switched Space off as a trigger.
- Another program can send Ctrl+Right as one event with the Control flag, without a Ctrl key of its own. Nothing took that Ctrl away again until somebody pressed the real one.

### Layer 3: Pass through both key-down AND key-up

macOS (and Windows) require a complete key-down + key-up cycle for shortcuts to trigger. The original bug:

| Event | Engine response | OS sees |
|-------|----------------|---------|
| Cmd down (FlagsChanged) | PassThrough | Cmd down |
| Space down (KeyDown) | **PassThrough** (bypass) | Space down |
| Space up (KeyUp) | **Suppress** (trigger key default) | *nothing* |
| Cmd up (FlagsChanged) | PassThrough | Cmd up |

The OS saw Cmd+Space down but never saw Space up — so the shortcut didn't fire.

Fix: track bypass state with `trigger_bypassed: AtomicBool`. When `clx_dn` returns bypass=true, set the flag. On the subsequent key-up for the same trigger key, check the flag and return `PassThrough` instead of `Suppress`:

```rust
// Key down:
if self.clx_dn(code) {
    self.trigger_bypassed.store(true, Ordering::Relaxed);
    return CoreResponse::PassThrough;
}

// Key up:
if self.trigger_bypassed.swap(false, Ordering::Relaxed) {
    return CoreResponse::PassThrough;  // complete the down+up pair
}
self.clx_up(code);
```

### Layer 4: Never suppress modifier FlagsChanged events (macOS)

On macOS, the CGEventTap hook always passes through `FlagsChanged` events (modifier key presses). Suppressing them would prevent macOS from tracking modifier state, breaking all modifier-based shortcuts system-wide. The engine still processes them internally for its own state tracking.

## Debugging

Add `eprintln!` in these locations to diagnose bypass issues:

1. `clx_dn` — log `modifier_held`, `non_modifier_held`, `bypass`, `held_keys`
2. `hook.rs` FlagsChanged handler — log keycode, pressed state
3. `hook.rs` KeyDown handler — log CGEvent flags (`event.get_flags().bits()`)

Check that:
- Cmd FlagsChanged events reach the engine (not being filtered)
- LWin or RWin is in `held_keys` when Space arrives
- Both Space down AND Space up return PassThrough when bypassed

## Files involved

- `rs/core/src/engine.rs` — bypass logic, `trigger_bypassed` flag, `sync_modifiers()`
- `rs/adapters/macos/src/hook.rs` — `modifiers()`, FlagsChanged always PassThrough
