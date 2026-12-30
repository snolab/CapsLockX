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
clx-do -i                               # a prompt, goes on after a mistake
```

`clx do …` and `clx run <file>` do the same from the main binary, which is
larger and slower to start.

| Exit status | Meaning |
|---|---|
| 0 | every line was performed |
| 1 | at least one was not; stderr says which and why |
| 2 | clx is not running |
| 3 | the time of a `wait`, `click … 5s` or `fill … 5s`, or the tries of a `repeat … until`, ran out |
| 64 | bad usage, or a line is not written correctly |

A failed line does not stop the ones after it, except in a drag and in a script
that works with elements, see below.

## The manual

<https://capslockx.com/clx-lang/> teaches the language. Its source is `docs/clx-lang/`, and
its examples run in the page: `clx-do.wasm` is the interpreter in `rs/ipc/src`, and
`desk.js` answers in the place of clx, for one made-up window with a made-up clock.
After a change in `rs/ipc/src` run `docs/clx-lang/build.sh` and commit the result.
`node docs/clx-lang/check.cjs` runs every example and fails if the page says something
else, or if `clx-do.wasm` is older than the source.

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

## Elements, waiting and deciding

```sh
clx-do find                                       # what is in the front window
clx-do 'click button "Save"' 'wait text "Saved *" 10s'
clx-do 'click button "Restore" if exists'
clx-do 'type inputbox "Search" with "water bottle"'
```

`clx-do --help` describes these lines and has examples. How they work:

- `find`, `click` with an element, `type`, `wait`, `assert`, `if`, `repeat`, `print`
  and `fail` never reach clx. `clx-do` performs them with `? tree`, `m`, `click` and
  `k`, so netcat, plugins and `clx agent` do not know them.
- From the first of them on, a failed line ends the script. What follows was
  written for a window that is not there.
- A file and arguments are checked to the end before the first line is performed.
  From stdin, a line is performed when it comes, and a block at its `end`.
- `click` needs exactly one match, or a word that says which: `first`, `last`,
  `all`, `#2`. Things with the same name of which one lies in the other are one.
- When the pointer needed more than 0.3 seconds (`mode=human`), `click` looks once
  more, and clicks only if the element is still in its place.
- For half a second after an action, a place counts only when two looks agree on it,
  because the action can move things. Before the button goes down, the pointer must
  be where it was sent; a person at the mouse makes the line fail.
- `click … 5s` looks until the element is there and enabled, and clicks what that
  very look has found.
- `--hud` is a panel of `clx-do` itself. It does not need clx, and passes signals on.
- `type` clicks the field, waits until that field has the focus, presses Cmd+A
  (Ctrl+A on Windows), types, and reads the field again. An app without "Select All" fails there.
- Variables live in `clx-do`, for one run. The parser finds one that never gets a value;
  one that was given a value only in a branch that was not taken fails when it is used.
- `'single quotes'` exist for Windows: PowerShell 5 drops double quotes within an
  argument. `k 'text'` is rewritten to `k "text"` before it goes to clx.
- `beside` compares frames only: the middle of one lies within the height of the other,
  and neither contains the other.
- If `? tree` was cut off, a missing element counts as unknown, not as absent.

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
clx-do --mode human -f sort.clx   # for this script only
clx-do cfg mode=human    # from now on, for every client
clx-do cfg               # mode=human
clx-do 'cfg mode=god' 'drag 200 300 -> 600 300' 'cfg mode=normal'
```

| Mode | `m` | `click` | `drag` | `scroll` | `k` |
|---|---|---|---|---|---|
| `normal` | jumps | at once | even steps, a short pause at both ends | at once | at once |
| `human` | walks | presses for a moment | walks to the start and to the end | strokes that run out | key by key |
| `god` | jumps | at once | press, one jump, release, no pause | at once | at once |

`mode=human` as a line of its own, or `--mode human`, is kept with the connection and
is gone when that ends, so nothing has to be put back. It comes before `cfg`. `? mode`
answers with what counts for this connection. `kbd=laptop` and `mousemode=trackpad`
name the hand models that `human` uses; they are the only ones so far, and the default.

### Keys

`rs/core/src/rhythm.rs` plans when each key goes down and up. It gets the kind of each
key, never the character, so it cannot change what is typed. A network of 20 weights
gives the hold and the time to the next key; seven more numbers give the scatter, and
the times between modifier and key. They come from made-up typing until they are
trained:

```sh
cargo build -p capslockx-core --bin clx-rhythm --release   # in rs/
clx-rhythm demo "Hello"      # the plan, without typing
clx-rhythm check --made-up   # p50, p90, overlap, how alike neighbours are
clx-rhythm practice          # names a file to open; records only after a click
clx-rhythm train             # judged by recordings it has not learned from
clx-rhythm undo              # the rhythm before the last training
clx-rhythm delete --all
```

Recordings are in `~/.capslockx/typing`, the result in `~/.capslockx/rhythm.json`, both
readable only by their owner. Recordings hold times, kinds of keys, and how far
the finger had to go, which can tell which key it was. No rhythm uses that last part yet; whether it is worth more
weights can only be told from a person's own recordings. Never commit or
send either: a rhythm can identify a person.

What is planned is more than what the system gets:

| | Planned | macOS | Windows | Linux |
|---|---|---|---|---|
| Key down and up, overlaps | yes | yes | yes | both at the time of the down |
| Modifier before and after its key | yes | the key waits; modifiers travel inside its events | the key waits; modifiers go down and up right around it | like Windows |
| Key codes | no | for combos and named keys; typed characters carry only themselves | the same | as the platform does |

### Pointer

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
the preferences, and work on macOS and Windows. Each item has `text`, a frame `x y w h`
and its centre `cx cy`, which `m` takes as is. Where it applies there are also `value`
(`1` and `0` for a switch), `sort` (`ascending`, `descending`), `enabled: false`,
`focused: true`, `secret: true` for password fields, and for text fields `label`, which
is the label or the placeholder. `states: true` says that clx is new enough for these.


```sh
clx-do '? ocr' | jq -r '.items[] | select(.text == "Save") | "m \(.cx) \(.cy)", "click"' | clx-do
```

`? tree` uses the Accessibility permission clx already has and is exact, but
some apps, many Electron ones among them, expose little. It lists password
fields without their contents, and stops after 2 seconds or 5000 elements with
`"truncated": true`. `? ocr` sees whatever is visible, takes longer, and on macOS
needs Screen Recording for clx.

On Windows (`rs/adapters/windows/src/screen_read.rs`) the tree comes from UI Automation,
in one question for the whole window, or element by element if that takes over 2
seconds. `? ocr` uses the text recognition of Windows, which knows the languages that
are installed for the user. Both see nothing of a program that runs as administrator
unless clx does too. `covered: true` marks an element with another
window on its middle; `clx-do` does not click or type there.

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
