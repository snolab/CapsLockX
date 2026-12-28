# `clx-do`: drive the running CapsLockX

`clx-do` hands effect lines to the clx that is already running and prints what
it answers. It is a separate, std-only binary, so a call costs a few
milliseconds. The daemon does the work and holds the permissions.

```sh
clx-do 'k c-c'                          # one effect
clx-do 'm 400 300' 'w 100ms' 'click'    # several, in order
clx-do -f demo.clx                      # a file of lines
echo 'k "water bottle\n"' | clx-do      # stdin, performed as it arrives
clx-do '? pos'                          # prints: 400 300
```

`clx do …` and `clx run <file>` do the same from the main binary, which is
larger and slower to start.

| Exit status | Meaning |
|---|---|
| 0 | every line was performed |
| 1 | at least one was not; stderr says which and why |
| 2 | clx is not running |
| 64 | bad usage |

A failed line does not stop the ones after it, except in a drag, see below.

## Lines

The effect language is documented in `rs/core/src/effects.rs`. The control
socket adds queries:

| Query | Answer |
|---|---|
| `? ping` | daemon version |
| `? pos` | pointer, `x y` |
| `? tree` | controls and texts of the front window, as JSON |
| `? ocr` | texts seen in the front window, as JSON |
| `? ocr x y w h` | texts seen in a screen region |

Linux can move the pointer relatively only, so `m 400 300` and `? pos` answer
with an error there.

## Dragging

```sh
clx-do 'drag 200 300 -> 600 300'        # press, move there in steps, release
clx-do 'drag cur -> cur +300 0 r'       # from where the pointer is, right button
clx-do 'm 200 300' 'md' 'w 200ms' 'm 300 300' 'w 100ms' 'm 600 300' 'w 200ms' 'mu'
```

`md` and `mu` take a button too: `l` (the default), `r` or `m`. Between them
each `m` is one drag event, so many applications need two or more of them, and a
short `w` after `md`, before they start a drag. `k` and `scroll` work in between.

A button that stays down would make the computer unusable, so clx lets go when:

- a line or a query fails, or `click`, `drag` or a second `md` comes before `mu`,
- somebody else moves the pointer by more than 3 points, or lets the button go,
- the client goes away, or the script ends without `mu`,
- the button was down for 30 seconds,
- clx itself ends. On macOS the next clx does it after a crash or `kill -9`.

When a drag is stopped, the button is released where the pointer is then. The
line that notices it fails, the rest of that connection is refused, and the exit
status is 1. Connect again to go on. `md` and `mu` must be in the same call or the
same stream: `clx-do md` alone presses and releases.

Only macOS notices a killed client while a `w` is running, and a button that
somebody else let go; elsewhere the button goes up when the `w` is over. Linux
cannot read the pointer, so it does not see the owner's movements, `drag` answers
with an error there, and `mode=human` still jumps.

## Modes

```sh
clx-do cfg mode=human    # from now on, for every client
clx-do cfg               # mode=human
clx-do 'cfg mode=god' 'drag 200 300 -> 600 300' 'cfg mode=normal'
```

| Mode | `m` | `click` | `drag` | `scroll` |
|---|---|---|---|---|
| `normal` | jumps | at once | even steps, a short pause at both ends | at once |
| `human` | walks | presses for a moment | walks to the start and to the end | strokes that run out |
| `god` | jumps | at once | press, one jump, release, no pause | at once |

Walking follows a hand on a trackpad: a fast push that often falls short and
sometimes goes beyond, then up to five more until it is there, the last bit
slowly. How far each push gets and how long it takes comes from a network of 20
weights, trained on 257 recorded movements of one hand (`rs/core/src/human.rs`). Every walk is
different, and its end is exact. Half of them take under half a second, one in
ten over 1.2 seconds.

On the way the pointer can be up to about 80 points beside the straight line or
beyond the target, rarely more, also while it drags something. Where that matters,
use `normal`. The pointer moves 125 times a second. If somebody else moves it
meanwhile, the movement stops and the rest of the script is refused, so that no
click lands somewhere else.

`god` is for applications that can take it. A real drag and drop on macOS fails
without any pause before the release; write it as
`'m 200 300' md 'm 600 300' 'w 50ms' mu`. A `w` still waits, in every mode.

`speed=` means the same as `mode=`. clx forgets the mode when it ends.

## Reading the screen

`? tree` and `? ocr` are off until you tick **Let clx-do read the screen** in
the preferences, and work on macOS only. Each item has `text`, a frame `x y w h`
and its centre `cx cy`, which `m` takes as is:

```sh
clx-do '? ocr' | jq -r '.items[] | select(.text == "Save") | "m \(.cx) \(.cy)", "click"' | clx-do
```

`? tree` uses the Accessibility permission clx already has and is exact, but
some apps, many Electron ones among them, expose little. It lists password
fields without their contents, and stops after 2 seconds or 5000 elements with
`"truncated": true`. `? ocr` sees whatever is visible, takes longer, and needs
Screen Recording for clx.

## Two clients at once

A client keeps its turn between its lines, so two scripts do not type into each
other's words. A client that is silent for half a second gives the turn up.
A `w` counts as activity: `w 60s` makes other clients wait, and so does a button
that is down. Queries never wait.

## Protocol

Write lines, shut down the write half, read exactly one line back per line sent:
`ok`, `ok <data>` or `err <reason>`. On macOS and Linux netcat is a client:

```sh
printf '? ping\n' | nc -U ~/.capslockx/clx.sock
```

| Platform | Endpoint |
|---|---|
| macOS, Linux | `$XDG_RUNTIME_DIR/capslockx/clx.sock`, else `~/.capslockx/clx.sock` |
| Windows | `127.0.0.1`, port and token in `%LOCALAPPDATA%\CapsLockX\clx-ipc`; send `auth <token>` first |

`CLX_IPC` overrides the path for both daemon and client.

## Who can use it

Any process running as you. It can then type and click with the permissions clx
holds, without having been granted Accessibility itself. With screen reading on,
it can read the front window too. Other users cannot connect.

On Windows, a clx running as administrator accepts lines only from programs
that also run as administrator, because it can type into administrator windows.
clx's autostart runs it as administrator, so use `clx-do` from an administrator
terminal there. Like UAC itself, this is not a hard security boundary.
