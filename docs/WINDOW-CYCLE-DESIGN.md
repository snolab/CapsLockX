# Window Cycle (Space+Z) — Cross-Monitor + Cross-Space Design

> **Status (2026-12-28):** design note of 2026-03-24, built in part.
>
> - **macOS:** `Space+Z` walks through the windows of one display after the
>   other, then goes on to the next Space and from the last one back to the
>   first. All displays switch together, as on Windows, and not one after the
>   other as below. Spaces without a window are skipped. The code is in
>   `cycle_windows` in `rs/adapters/macos/src/output.rs`, and in `spaces.rs` next
>   to it. The order comes from the position of the windows, see
>   [window-cycle-stability.md](dev/window-cycle-stability.md). With one display
>   the switch is no longer done as in "Space switching" below, see
>   [macos-desktops.md](dev/macos-desktops.md).
> - **Windows:** as in "AHK behavior" below: one monitor after the other, then
>   the next virtual desktop.
> - **Card deck** (`Space+C`): built on both.
> - **Linux:** `Space+Z` and `Space+C` do nothing.

## Behavior before this design (broken)
- Only cycles windows on **current display**
- Wraps at boundary (never leaves current screen)
- 11 Chrome windows = stuck cycling Chrome forever

## AHK behavior (Windows)
```
Monitor 1 windows → Monitor 2 windows → next Virtual Desktop (all monitors switch)
```
Windows virtual desktops are shared across all monitors — switching desktop
changes ALL screens simultaneously.

## macOS difference
Each display has **independent Spaces** (default since 10.9 Mavericks).
Switching Space only changes one monitor, not all.

## New macOS behavior
```
Monitor 1, current Space windows
  → exhaust → Ctrl+Right (next Space on Monitor 1)
    → Monitor 1, next Space windows
      → exhaust all Spaces on Monitor 1
        → jump to Monitor 2, current Space
          → Monitor 2 Space windows
            → exhaust → next Space on Monitor 2
              → ... wrap back to Monitor 1 Space 1
```

### Boundary transitions:
1. **Last window on current Space of current monitor** → Ctrl+Right to switch
   to next Space on same monitor, then cycle first window there
2. **Last Space on current monitor** → move focus to next monitor (keep its
   current Space), cycle first window there
3. **Last Space on last monitor** → wrap to first monitor, first Space

## Card Deck Z-Order (Space+C Stacked Mode)

When arranging windows in stacked/cascade mode, the z-order follows a
**card deck fan-out** pattern centered on the current window:

```
Windows:  [1] [2] [3] [4] [5]
Current:           ^3

Z-order (top to bottom): 3 → 4 → 2 → 5 → 1

Position: cascade from bottom-left (window 1) to top-right (window 5).
Each window is offset +dx right and -dy up from the previous one.
(AXPosition uses Quartz coords: y=0 at top, y increases downward.)

Z-order: current window topmost, neighbors behind, farthest at back.

Visual result (5 windows, current = window 3):

![Card Deck Z-Order](card-deck-zorder.svg)

The cascade goes bottom-left → top-right. The current window is
like the center card in a fanned hand. Windows before it (lower index)
peek from the bottom-left, windows after (higher index) peek from
the top-right. Further from current = deeper in z-stack.
```

Algorithm: sort by distance from current index (descending). Farthest
windows are raised first (bottom of stack), current window raised last
(top of stack). This creates a beautiful card deck effect where you can
see the edges of all nearby windows fanning out from the active one.

Implemented on both macOS (AXRaise) and Windows (SetWindowPos).

### Geometry: right edge snaps to the display edge

The cascade only steps the **top-left** corner: window `k` sits at
`x = ax + dx*k`, `y = ay + dy*k` (`dx = min(72, aw/n)`,
`dy = min(32, ah/n)`). Rather than giving every window a fixed shared
width, each window's **right edge is pinned to the display's right edge**:

```
w = (ax + aw) - x       # right edge == ax + aw for every window
```

So width shrinks one step per card (top window = full width, each lower
window narrower by `dx`), and all right edges line up flush against the
screen's right side. Height keeps the prior rule (the bottom-most window's
bottom edge reaches the work-area corner). See
`rs/adapters/macos/src/output.rs::arrange_windows` (`ArrangeMode::Stacked`).
`SideBySide` (Shift+Space+C) is unaffected.

### Implementation:
- Remove `windows.retain(|w| w.display_id == current_display)` filter
- Cycle all on-screen windows across all monitors (`kCGWindowListOptionOnScreenOnly`)
- At list boundary: inject `Ctrl+Right` keystroke (switches Space on focused monitor)
- Wait 300ms for Space animation
- Re-enumerate windows on new Space
- If no new windows (already on last Space): move mouse to next monitor and repeat

### Space switching:
- Use `CGEventPost` to inject `Ctrl+Right` / `Ctrl+Left` keystrokes
- This is the same approach as yabai and other tiling WMs
- No private SkyLight API needed
- Works with "Displays have separate Spaces" ON (default)

### Monitor focus:
- To make Space switch happen on a specific monitor, move the mouse cursor
  to that monitor first (`CGWarpMouseCursorPosition`)
- Then inject Ctrl+Right — macOS switches the Space of the monitor under the cursor
