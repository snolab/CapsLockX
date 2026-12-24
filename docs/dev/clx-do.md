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

A failed line does not stop the ones after it.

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
A `w` counts as activity: `w 60s` makes other clients wait. Queries never wait.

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
