# `clx-do`: drive the running CapsLockX

`clx-do` hands lines to the clx that is already running and prints what it answers. It is a
separate, std-only binary, so a call costs a few milliseconds. The daemon does the work and
holds the permissions.

What the lines mean is defined in [The clx language](../clx-lang/language.md), with the exit
status, the codes of failures and the fields of `--json`. This page tells how it works inside.

```sh
clx-do 'k c-c'                          # one effect
clx-do 'm 400 300' 'w 100ms' 'click'    # several, in order
clx-do -f demo.clx                      # a file of lines
echo 'k "water bottle\n"' | clx-do      # stdin, performed as it arrives
clx-do '? pos'                          # prints: 400 300
clx-do -i                               # a prompt, goes on after a mistake
clx-do --json -                         # for programs: a line in, a JSON object out
clx-do --help                           # all lines on one page, to look them up
clx-do --language                       # the definition of the language
clx-do --skill                          # a short guide to give to an AI agent
clx-do --listen --once "name"           # ends when the user presses CLX+M
```

`clx do …` and `clx run <file>` do the same from the main binary, which is
larger and slower to start.

The first failure ends a script, from wherever its lines come. Only at the prompt, and
with `resume` after `--json -`, it goes on.

## What programs may do

Nothing, until you allow it. The switches are in the preferences, under
**Agents and scripts**, and the first three also in the setup window of the Mac:

| Switch | In the settings file | For |
|---|---|---|
| **Let clx-do type and click** | `clx_do_act` | `k`, `m`, `click`, `drag`, `scroll`, `fill`, `type`, … |
| **Let clx-do read the screen** | `clx_do_read` | every line that names an element, app or window; `? tree`, `? ocr` |
| **Let clx-do take pictures of the front window** | `clx_do_capture` | `capture`, `? capture` |
| **Let clx-do see the whole screen** | `clx_do_whole_screen` | `capture` and `? ocr` beyond the front window. By itself it allows nothing |

A change counts at once, also in the middle of a line: a long text or a slow movement
stops. While one of the first three is on, the icon of CapsLockX has an orange dot, and its
menu can turn all of it off. `clx-do '? caps'` tells what works on this system and what is
allowed. Each time a program takes a picture, an orange frame shows for a moment what of.

While the screen is locked, or an administrator prompt of Windows is open, clx neither
types nor reads for a program: the keys would go into the password field. On Linux it
does not notice a locked screen.

Linux has no preferences yet. Put `{"clx_do_act": true}` into the file
`~/.config/CapsLockX/config.json` there. Only `k`, `m +10 -5`, `click`, `md`, `mu`,
`scroll` and `w` work so far; the rest fails with `not_supported`.

The check is in `rs/core/src/control.rs` (`needs`, `Shared::may`), the switches are in
`rs/core/src/access.rs`. It is made for each effect, not for each connection.

## Results for a program

With `--json` every statement gives one JSON object on one line, and nothing goes to
stderr:

```sh
clx-do --json 'click button "Save" timeout 5s'
{"line":1,"ok":true,"ms":412,"elements":[{"role":"Button","name":"Save","x":803,"y":214,"frame":[763,202,80,24]}]}
```

The first failure ends the script. With `clx-do --json -` a program writes a line and
reads an object, in turn. After a failure every line gets `skipped` until the line
`resume`, so that a program that writes ahead does not go on in the wrong window.

A failure has a `code`, which stays the same when the wording of `why` changes. They are in
`rs/ipc/src/code.rs`. Add new ones there, and do not change the meaning of one. `may_pass`
says which of them `timeout` tries again.

## When the user calls an agent

`CLX+M` calls the agent that listens. If none does, it shows how to connect one: a text to
copy, the switches, and who has come. Shift+M always shows that.

- `clx-do --listen "name"` asks `? call <since> name` and waits. The answer comes when the user
  presses the keys, or after 20 seconds without data, so that each side notices when the other
  is gone. Then it writes one line and asks again. With `--once` it ends, after a `? ping`.
- A call counts as heard when the next line comes from the client, and that is after it has
  written its own. So clx notices a `clx-do` that has ended or hangs, and calls the agent that
  came before it, or shows how to connect one. It does not notice when nobody reads the line.
- After a call with `--once` the agent is at work for up to two minutes: until it listens again,
  the keys only say that it was called already.
- The agent that came last is called first. `<since>` is when the client was started, in seconds
  since 1970, so the order stays when clx is started anew. `? caps` has all names under `agents`,
  and under `last_agent` the one that listened last, if none does now.
- It needs no switch. Without "read the screen" the agent does not learn what is in front.
- The plain line names the app and not the title of the window: that can be text by
  anybody, and the line comes to an agent as if from the user.

It is in `rs/core/src/calls.rs`, `rs/core/src/modules/agent.rs` and `rs/ipc/src/listen.rs`.

## The four texts about the language

| Text | For | Source |
|---|---|---|
| [The clx language](../clx-lang/language.md) | the definition, all of it | `docs/clx-lang/language.md`, which is also a part of `clx-do`: `--language` |
| `clx-do --help` | looking something up | `rs/ipc/src/help.txt` |
| `clx-do --skill` | AI agents | `rs/ipc/src/skill.md` |
| [The manual](https://capslockx.com/clx-lang/) | learning it | `docs/clx-lang/index.html` |

A test in `rs/ipc/src/tests/programs.rs` reads every example in the first three, and looks
whether they have every word, state and code that the program knows.

The examples of the manual run in the page: `clx-do.wasm` is the interpreter in `rs/ipc/src`,
and `desk.js` answers in the place of clx, for one made-up window with a made-up clock.
After a change in `rs/ipc/src` run `docs/clx-lang/build.sh` and commit the result.
`node docs/clx-lang/check.cjs` runs every example and fails if the page says something
else, or if `clx-do.wasm` is older than the source.

The number of the language is `LANGUAGE` in `rs/ipc/src/lib.rs`. It becomes higher when words
are added, and `? caps` tells the one of the clx that runs. A script that was right before must
not change its meaning.

## Lines

`clx-do` performs most lines itself. What reaches clx is read by `rs/ipc/src/effect.rs`, on both
sides: `clx-do` asks it about every line before the first one is performed, and clx does what it
gives. These are keys, pointer, `w`, `open app`, `switch to` and `tell`, and some that only `clx-do`
writes:

| Line | Does |
|---|---|
| `m to X Y`, `drag to X Y -> to X Y`, `scroll down 45px` | the same as without `to` and `px`, but for places left of the main display, and for exact ways |
| `open app "name" 15000ms` | gives the program so long to come to the front |
| `reveal ID` | asks the program to scroll to an element that `? tree all` has told |
| `pick ID` | asks the program to take an entry of a list, where no click can reach it |

The control socket adds queries:

| Query | Answer |
|---|---|
| `? ping` | daemon version |
| `? caps` | what works here and what is allowed, as JSON: `act`, `points`, `read`, `ocr`, `capture`, `whole_screen` are `ok` or say why not; `agents` are the names of those that listen, `last_agent` the one that did |
| `? call`, `? call <since> name` | for `clx-do --listen`: waits until the user presses `CLX+M`, up to 20 seconds. `at` and `until` (ms since 1970), `app` and `window` in front, as JSON |
| `? pos` | pointer, `x y` |
| `? mode` | the mode that counts for this connection |
| `? tree` | controls and texts of the front window, as JSON |
| `? tree all` | the same, with what is scrolled out of view |
| `? ocr` | texts seen in the front window, as JSON |
| `? ocr x y w h` | texts seen in a part of it, or of the screen |
| `? ocr window x y w h` | the same, but only as much of it as lies in the front window |
| `? ocr screen` | texts seen on the screen that has the front window on it |
| `? capture …` | the same four, for a picture: `png` in base64, one pixel for each point |
| `? hit ID x y` | `by`: what gets a click there in the place of that element. `around`: only something that it is in. `{}`: the element, as far as anybody can tell |
| `? ready` | comes when a click where the pointer is would be a click of its own, and get to what lies there: `ready_to_press`. Fails if the system keeps clx away from it: `can_point_here` |

## Elements, waiting and deciding

The lines that look at the window never reach clx, and netcat and plugins do not know them.
`clx-do` performs them with `? tree`, `m`, `click` and `k`. The parser is in
`rs/ipc/src/script.rs`, the interpreter in `rs/ipc/src/run.rs`.

- A file and arguments are checked to the end before the first line is performed.
  From stdin, a line is performed when it comes, and a block at its `end`. What only the computer
  knows, such as whether its keyboard has a key, is found when it is the turn of the line.
- Variables live in `clx-do`, for one run. The parser finds one that never gets a value;
  one that was given a value only in a branch that was not taken fails when it is used.
- `'single quotes'` exist for Windows: PowerShell 5 drops double quotes within an
  argument. `k 'text'` is rewritten to `k "text"` before it goes to clx.
- `--hud` is a panel of `clx-do` itself. It does not need clx, and passes signals on.

**Endings.** `timeout`, `if exists` and `if possible` are one `Ending` for every line: how long
it is tried again, and which failures it forgives. A time is one word, read by `rs/ipc/src/time.rs`
for `clx-do` and for clx, and written the same way in messages. Nothing waits for a time that is not in
the script, except `open app`: clx gives a program 15 seconds. `give_up` is the only place that reports one,
and sets `$LAST_ERROR`. What was done halfway, such as three of five clicks, counts as another
failure than `not_found`, so `if exists` does not hide it.

**When a place counts.** A line looks once, but not at something that moves:

- For half a second after an action, a place counts only when two looks agree on it. And that something is not
  there, or that a `not …` is true, is only believed after that time.
- What a menu or list of the same program covers gets 0.6 seconds, because it may be closing.
- What is on a page that is not complete yet is left alone until it is, for 3 seconds at most, and once for each page:
  `is_loading`. A page shows its buttons before its scripts have run. A click then got to the button, the
  line went well, and nothing happened. `find` and what fails say it as well.
- A page that clx sees for the first time is left alone for 0.2 seconds (`Pages::mark_new`), and `wait` lasts so long too,
  because a key can come next. Firefox throws away what is clicked in the first 0.1 seconds of a page, so that nobody
  can be made to click on what has just come under the pointer. clx was quick enough to lose clicks by that.
- A browser that has just started has a window, but does not tell about its page for up to 4 seconds.
  `rs/core/src/pages.rs` remembers which programs have pages. The answer then has `lacks_page`, and the first line
  that looks waits for the page, once in a script. After that nothing is called missing, but `unclear`.
- What was seen counts for 0.3 seconds: `Seen`. A click goes in this order: `m`, `? ready`, one more look if that took
  longer, `? hit` on a page, `? pos`, `click`. So nothing that takes its time comes after the last look. If the
  element has gone or moved by then, the line begins anew: `still`, `Stop::Missed`.
- Before the button goes down, the pointer must be where it was sent; a person at the mouse
  makes the line fail with `interrupted`.
- Before a click on something in a page, `? hit` asks the browser what is at that place. The tree does not tell
  that something of the page lies there, and some browsers tell what has scrolled out of a box as if it
  could still be seen. `rs/core/src/hit.rs` decides whether what is there is the element, or a part of it.
  A program that does not answer gets the click. Between the lines of a link there is only its paragraph,
  so a link is also asked about at the ends of its first and its last line. Edge and Chrome never tell that
  a point is on an entry of a menu or a list, a tab or a radio button that a page has made itself: `once_told`.
  The address of a link that they show in a corner gives way to the pointer. On Windows it would get the click
  until it has, so that waits for it: `ready_to_press`.
- Two lines with a click are two single clicks, also at the same place. clx tells macOS the number of each click,
  so there it only begins to count anew. Windows goes by place and time, so there the second one waits for up to
  half a second, in `? ready`. `click` is the main button for those who have exchanged the two as well.
- What asks about `on` or a sorted list waits while a browser is `waking`, see below.

**Which one.** `click` needs exactly one match, or a word that says which. A button and the text on
it, a cell and the one link in it, or a checkbox and its text are one thing: `merge` and `says_nothing_new` leave out
what adds nothing. What is in what goes by `depth` in `? tree` where that says so, otherwise by the frames: a button can
be larger than its cell, and with fractions of a point a text can stick out of its link. `in` goes by `depth`, too.

`beside` first asks what both are in. If that is the same entry of a list or row of a table, they belong together
(`ROWS`). An entry within that entry, such as a file in a folder of a tree, is a row of its own. Only if nothing of
that matches, the frames decide: the middle of one lies within the height of the other. Otherwise the button of
another panel, which happens to be at the same height, would make the line `ambiguous`. Neither may be in the
other, except in an entry, and what lies on top of a row is not in it, such as a header that stays where it is:
`beside`, `surrounds` and `lies_on` in `rs/ipc/src/view.rs`.

If the tree was cut off, a missing element counts as unknown, not as absent. So does a text that
was cut off, if the name could still fit. `#2` is counted at the end, among what is left and can be seen.

**The same names everywhere.** Each system and each browser tells something else of the same page. What one of them can
tell, the others have to tell as well, and `rs/ipc/tests/` and the pages of the desktop tests hold them to it:

- An entry of a list and a cell are called like all that is in them. Windows tells it so. On macOS `joined` in
  `rs/adapters/macos/src/tree.rs` puts it together, with a space where there is one to be seen.
- The dot or the number in front of an entry is left out, also of its name, in which Firefox on Windows has it. There
  it is a text of its own at the beginning, before the place where the entry begins, and only by that
  "1. " is told from "1.5 l water": `take_marker` in `rs/adapters/windows/src/screen_read.rs`.
- Firefox on Windows keeps the pages of the tabs behind in its tree. They are left out: `is_away`.
- On macOS a text on a link or in a cell is told as well. `text` without a name would find those only there, so it goes
  by what `find` prints: `texts` in `rs/ipc/src/view.rs`.
- Firefox on macOS does not say that a `<dialog>` is one. While that waits for an answer, it is all that is left of the
  page. `has_question` finds it by that, if it is new since the last look at the same page, and in the middle of it. One
  that was open before the first look, and one that does not wait, stay groups without a name.
- Firefox counts the line around a box that scrolls to what is in the box. So `? hit` asks it a little beside
  the point, too: `near` in `rs/core/src/hit.rs`.

A role that nothing with that name has can stand for a near one, `is_alike`. `matching` asks that only of what
`beside` and `in` leave. Otherwise a button elsewhere would hide the menu button in the row that is meant, and
`not …` would be true. For the same reason `beside text "…"` takes texts, cells and links alike, `Near::Always`: a
loop over the rows of a table must not end at once because the same word also stands over the table.
In a line that looks several times, `pin` keeps the exact one once it was there, so that a group of the same name
does not stand for a dialog that has closed.

Only if nothing at all matches, `labelled` looks for a field or a list to which the program gives no name, or
only what is chosen in it, as Firefox does. It is called like the nearest text in front of it in its row, or right
over it.

**Not there, or only out of view.** `? tree all` can take twice as long as `? tree`. So what can be seen decides alone
where nothing that is out of view could change it, and only there (`find_once`): the line has a `#2`, or it names no
row, list or dialog, what was found is exactly that and not only like it, and one that can be seen will do. In every
other case the look at everything decides, and what can be seen comes first in it. Before that was so, lines
clicked the wrong thing and said that it went well: the button of a card whose name had been scrolled away was not
counted, and a head of a column stood for a button further down. While a line waits, the
looks at everything take a quarter of the time at most. Conditions with `or` between them share their looks.

If the window has more in it than one look can take, nothing is called missing. That is `unclear`, also for
`if exists`, `not …` and `until`. Only `#1` asks about what can be seen and about nothing else.

**Not there, or hidden by a question.** While `<dialog>` is open as a modal one, browsers take the rest of the page out
of what they tell. They do not do that for `aria-modal`, and no browser says it. But then the page
has nothing in it besides that one `Dialog`, and that is the sign: `question` in `rs/ipc/src/view.rs`. A `not …` about
anything outside of the dialog is `unclear` then, and so is everything that is only not found there, also with `if exists` and
for `if`. Otherwise a loop over a list would end as if it had done all of it. Only `repeat … until` goes on with its
lines, because they may be what answers the question.
The message tells what the dialog says, because an agent does not see it, and took it for another one on the page.

**The order.** `find` prints from top to bottom, row by row, and `#2` counts that way. What has several rows in it, such
as a table, comes before them: `in_reading_order`. It is no row itself, though its middle lies in one.

**`fill`** clicks the field, waits until it has the focus, selects everything (Cmd+A, Ctrl+A), types,
and reads the field again. If the text was only put in, it tries the other way to select everything,
which old fields of Windows need. If the field took only a part, it is filled once more, but not with a new
line in the text, which can have sent it. In `mode=human` it looks again every dozen characters whether the
field still has the focus.

**`choose`** clicks the list, unless its entries are in it anyway, and takes as entries what is part of it, and
what is there now that was not there before. If nothing has come, it clicks at the right end of a ComboBox, where
that has its arrow. An entry out of view is brought up; if that does not work, `pick` lets the program take it. On
the entry of a menu it waits until that stands out, because a click on a menu that still moves takes the one
beside it. Then the list has to show the entry, and to be gone. If the entry is not there, Esc closes the list,
but only what has come on it or right beside it: otherwise it would close the dialog. The same goes for a list of
earlier entries that a browser opens when a field is clicked or typed into, and that lies on what comes next (`put_away`):
Esc is pressed only if entries have come that were not there before, and never for a question. While Edge shows such
a list, it takes the first `backspace` for itself, so `fill … with ""` sends that once more.

**Scrolling.** `bring` tries `reveal` first. Many programs cannot do that, so then it turns the wheel in the
middle of `view`, and learns from the first turn how far a turn goes. It keeps the pointer off fields, because some
change their value with the wheel. `scroll to` is only that. A line that clicks does it when nothing that matches can be
seen, but not in the half second after an action: a menu that slides in is out of view for a moment. It also does it
once if something of the page lies on the element, and gives up when that stays so in the middle of the page. A page
can make an element anew when it comes into view, so what has gone meanwhile is looked for by its name once more.

**`capture`** is `? capture`, and `clx-do` writes the file, with the rights of whoever called it.
clx keeps none. Before macOS 14 the picture lies in the temporary folder of the user for a moment.

An answer to a question, a line with `?`, has to come within 40 seconds. Otherwise the
connection counts as lost.

## Dragging

```sh
clx-do 'drag 200 300 -> 600 300'        # press, move there in steps, release
clx-do 'drag cur -> cur +300 0 r'       # from where the pointer is, right button
clx-do 'm to -1200 300'                 # a display to the left of the main one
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

Linux does not notice a killed client while a `w` is running, so there the button
goes up when that is over. Only macOS notices a button that somebody else let go.
Linux cannot read the pointer, so it does not see the owner's movements, `drag`
answers with an error there, and `mode=human` still jumps.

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

`? tree` and `? ocr` need **Let clx-do read the screen** in the preferences, `? capture`
needs **Let clx-do take pictures of the front window**. They work on macOS and Windows.
Each item of the first two has `text`, a frame `x y w h`
and the point `cx cy` where a click on it goes, which `m` takes as is: the middle, or the
box of a checkbox that is much wider than its words.

```sh
clx-do '? ocr' | jq -r '.items[] | select(.text == "Save") | "m \(.cx) \(.cy)", "click"' | clx-do
```

Items of `? tree` have more, where it applies:

| Field | Is |
|---|---|
| `role` | the same word on both systems, see `common_role` (macOS) and `role_of` (Windows) |
| `id` | the same for the same thing in every look |
| `depth` | in how many of the listed things it lies. What follows an item and is deeper is part of it |
| `label` | of a text field: its label, or its placeholder |
| `value` | what a field or a list holds; for what can be on `1`, `0`, or `2` if it is mixed |
| `length`, `more: true` | the text is longer than 10,000 characters, and was cut there. `length` is how many `value` has, `more` is for `text` and `label` |
| `sort` | `ascending`, `descending` |
| `selected` | `true` or `false` for what can be selected |
| `enabled: false`, `focused: true`, `secret: true` | greyed out, gets the keys, a password field |
| `covered: true` | something lies on its middle. `by` is what that is called, and `own: true` says that it is of the same program |
| `loading: true` | of a `WebArea`: the page is not complete. Firefox tells that only on macOS |
| `new: true` | of a `WebArea`: clx saw the page for the first time less than 0.2 seconds ago |
| `out: true` | scrolled out of view, only with `? tree all`. `view` is the part of the window that would show it |

Of the whole answer, `app` and `window` are what is in front (on macOS the active app, which can be without a
window while another one lies there), `also` other names of the program,
`states: true` says that clx is new enough for the states, and `waking: true` that the program is
about to tell more: Chrome says what is on, and how a list is sorted, only to a screen reader,
and only some seconds after one has come. So on macOS clx counts as one for Chrome and what is built on
it, until nobody has looked for a minute. If clx is killed meanwhile, the next one takes it back.
`lacks_page: true` is for a browser that has not told about its page yet, and `truncated` is there as well then.

`? tree` uses the Accessibility permission clx already has and is exact. It lists password
fields without their contents, and stops after 6 seconds or 40,000 elements with
`"truncated": true`. A long article has some 7000, and takes one to three seconds. `? ocr` sees whatever is visible, takes longer, and on macOS
needs Screen Recording for clx, as `? capture` does.

Both look only at the front window with the menus, lists and dialogs that are open on it,
also where another window covers it. What is beyond needs the last switch: `screen`, or an
area that leaves the window. The answer has the `frame` that was looked at, and `app` and
`window` if it was only the window.

On macOS the pictures come from ScreenCaptureKit, before macOS 14 from `screencapture`, both
in the helper `clx-ocr` (`rs/adapters/macos/src/bin/clx-ocr.swift`). On Windows the window
draws itself (`rs/adapters/windows/src/picture.rs`). There, `capture` and `? ocr` fail with
`not_supported` for a window whose program forbids pictures, and with `screen` such a window
is black or missing. On macOS clx cannot tell: depending on the version, the window is in the
picture all the same, or the picture is plain grey.

On Windows (`rs/adapters/windows/src/screen_read.rs`) the tree comes from UI Automation,
in one question for the whole window, or element by element if that takes over 2
seconds. It is the control view, and the texts that Windows leaves out of that: an entry of a list with a text and a
button is called like both, and without them nobody would find the text. `? ocr` uses the text recognition of Windows, which knows the languages that
are installed for the user. Both see nothing of a program that runs as administrator
unless clx does too. Windows also throws away what clx types and clicks there, without a word, so clx asks before
it presses anything whose window is under the pointer. A program that does not answer has a second to do so, and then
the reason names it.

Of something that is larger than what shows it, such as a long text or a page, the part that can be seen counts as
all of it. What counts as out of view, besides what lies outside of the window or of what scrolls:

- On macOS the 3 points inside the edges of a window, because a click there changes its size.
- On macOS the rows of a table that lie under its header. Browsers scroll the header away with them.
- On macOS in Chrome and what is built on it, what is only a point or two high or wide at the edge of what
  cuts it off. It tells everything that is out of view like that.
- On Windows the edges of a maximized window, which lie beyond the screen and under the taskbar.

So of a page in Chrome on macOS nobody could tell what is beside what, once it is out of view. But each text of the
page says where it really is, if one asks for the place of its characters, and how far to the right a thing is stays
true. `rs/adapters/macos/src/unfold.rs` puts the rest between the texts: by their order, by the blocks that they are
in, and so that nothing lies on something else. On ten public pages nine of ten buttons and links came within a few
points of their real place. It is wrong for pictures that stand across several columns, and it cannot work where a page
has put off its layout. A line that clicks scrolls there first, and looks again. Chrome tells the places only after
it has taken clx for a screen reader, one or two seconds after the first look: the answer has `waking` until then.

What a box within a page hides is told at the place where it would be if the box were longer, and there is something
else. `beside` does not put the two together, if the program says that the first is hidden. Safari does not.

## Trying it on a desktop

`rs/adapters/macos/tests/clx-do.py` and `rs/adapters/windows/tests/clx-do.ps1` run in the CI, on
machines with a real desktop. Each opens a window of its own, and then the page
`rs/ipc/tests/shop.html` in Safari and in Edge, where both perform the same script,
`rs/ipc/tests/shop.clx`. A line that works only on one system or in one browser fails there.

To try a build by hand while another clx runs, give it a socket of its own. It then has no hook
for the keyboard, and does everything, whatever the settings say:

```sh
cd rs
CLX_IPC=/tmp/try.sock CLX_DO_READ_IN_TEST=1 \
  cargo test -p capslockx-macos --bin capslockx serve_for_a_while -- --ignored
CLX_IPC=/tmp/try.sock clx-do find
```

## Two clients at once

A client keeps its turn between its lines, so two scripts do not type into each
other's words. A client that is silent for half a second gives the turn up.
A `w` counts as activity: `w 60s` makes other clients wait, and so does a button
that is down. Queries never wait.

## Protocol

Write lines, shut down the write half, read exactly one line back per line sent:
`ok`, `ok <data>` or `err <code>: <reason>`. On macOS and Linux netcat is a client:

```sh
printf '? ping\n' | nc -U ~/.capslockx/clx.sock
```

| Platform | Endpoint |
|---|---|
| macOS, Linux | `$XDG_RUNTIME_DIR/capslockx/clx.sock`, else `~/.capslockx/clx.sock` |
| Windows | `127.0.0.1`, port and token in `%LOCALAPPDATA%\CapsLockX\clx-ipc`; send `auth <token>` first |

`CLX_IPC` overrides the path for both daemon and client.

## Who can use it

Any process running as you, for what you have switched on. It then types, clicks and
reads with the permissions clx holds, without having been granted Accessibility
itself. Other users cannot connect.

The switches are for programs that keep to them, and against accidents. A program that
runs as you can also change your settings file.

On Windows, a clx running as administrator accepts lines only from programs
that also run as administrator, because it can type into administrator windows.
clx's autostart runs it as administrator, so use `clx-do` from an administrator
terminal there. Like UAC itself, this is not a hard security boundary.
