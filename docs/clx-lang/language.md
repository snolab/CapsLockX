# The clx language, version 1

Lines that operate a computer by the names of what is on the screen: find it, click it, fill it,
wait for it. `clx-do` performs them with the CapsLockX that is running, on macOS and Windows.

```clx
open app "Tea Shop"
click button "New order" timeout 5s
fill inputbox "Name" with "Ann"
click button "Not now" if exists
wait text "Saved *" 10s
```

The program and the names in the examples are made up. This page defines the language.
`clx-do --language` prints it for the version that you have, and the
[manual](https://capslockx.com/clx-lang/) teaches it, with examples that run in the page.

## A script

- One line does one thing. The lines are performed in order.
- The first line that fails ends the script, unless its [ending](#endings) forgives that.
- `if` and `repeat` begin a block, and the line `end` ends it.
- A line that begins with `#` is a comment. Empty lines and spaces around a line do not count.
- The words of the language are in small letters. Only [roles](#roles), such as `Button`, can be in any case.
- A file, and lines given as arguments, are checked before anything is done. If one of them is not
  written correctly, none is performed. Lines from stdin are checked as they come.

## Grammar

`[ ]` can be left out, `|` separates what to choose from, and words in capitals are explained below.

```text
find [all] [THING] [beside THING]… [in THING]             ENDING
click [WHICH] ELEMENT [BUTTON] [xN]                       ENDING
choose NAME in ELEMENT                                    ENDING
turn on|off [WHICH] ELEMENT                               ENDING
fill [WHICH] ELEMENT with TEXT                            ENDING
type TEXT into [WHICH] ELEMENT                            ENDING
read [uniq | first | last] ELEMENT into $name             ENDING
scroll to [uniq | first | last] ELEMENT                   ENDING
drag ELEMENT to ELEMENT                                   ENDING
open app TEXT                                             ENDING
switch to app NAME | switch to window NAME                ENDING
capture [ELEMENT | X Y WIDTH HEIGHT | screen] to TEXT     ENDING
wait CONDITION                                            ENDING, with a time
assert CONDITION                                          ENDING

if CONDITION [[timeout] TIME]    lines    [else    lines]    end
repeat N [until CONDITION]       lines    end

let $name = TEXT      print TEXT      tell TEXT      fail TEXT

k KEY [xN]      k TEXT      retype TEXT      commit
m POINT         click [BUTTON] [xN]          dbl [BUTTON]
drag POINT -> POINT [BUTTON]                 md [BUTTON]      mu [BUTTON]
scroll up|down|left|right [N | Npx]          w TIME

mode=human|normal|god      kbd=laptop      mousemode=trackpad      cfg mode=…
? QUESTION

ENDING     [[timeout] TIME] [if exists | if possible]     in any order
ELEMENT    THING [beside THING]… [in THING]               in any order
THING      [ROLE] [NAME] [#N]                             at least a role or a name
WHICH      uniq | first | last | all                      not together with #N
CONDITION  FACT [or FACT]…                                it is enough if one of them is true
FACT       [not] ELEMENT [STATE]  |  [not] app NAME  |  [not] window NAME  |  [not] $name is NAME
STATE      on | off | mixed | selected | enabled | disabled | focused | ascending | descending
           | value NAME
TEXT       one or more of "text" and $name, one after the other: they become one text
NAME       a "text", in which * stands for anything, a $name, or both in turn: "Page " $n " of *"
TIME       500ms | 1.5s | 1m30s       numbers with y, d, h, m, s or ms, the larger unit first,
           without a space
POINT      X Y | to X Y | +DX -DY | cur +DX -DY | cur     the last one only for `drag`
BUTTON     l | r | m      also left, right, middle
```

## Texts and names

- Quotes are `"double"` or `'single'`; both mean the same. Within them `\n` is a new line, `\t` a tab,
  `\"` and `\'` a quote, `\\` a backslash, `\*` a star, and `\$` a dollar sign. Before anything else a backslash is
  a mistake.
  Only in the name of a picture it is just itself: `capture to "C:\temp\new.png"`.
- A NAME has to be the whole name, with upper and lower case. `*` stands for any text, also none:
  `"Saved *"` begins so, `"*CPU*"` has that in it. Spaces at the beginning and at the end do not count, and
  every kind of space is the same.
- `$name` is a variable: the letters a to z, small or large, digits and `_`, no digit first. It holds a text. In
  a NAME, a star that comes from a variable is only a star.
- A variable stands outside of the quotes: `print "found " $count`. Within them, `$count` is a mistake if the script
  has such a variable, and otherwise just these characters.
- A variable that has no value is a mistake. So is an empty one as a NAME, and no ending forgives that:
  ask `if not $name is ""` before.
- CapsLockX tells at most 10,000 characters of a text. If it takes more to know whether a line is right, the line
  fails with `unclear`.

## Elements

An ELEMENT is something in the window in front: a button, a text, a row. `find` prints all of them,
as the other lines take them.

| Write | It is |
|---|---|
| `button "Save"` | a role and a name |
| `"Save"` | any role |
| `button` | any name |
| `inputbox "Search"` | a field: a TextField, a TextArea or a ComboBox, by its label, or else its placeholder |
| `button "Remove" #2` | the second of those that match, from top to bottom, then left to right |
| `button "Remove" beside text "tea.txt"` | the one that has another element in its row. With several `beside`, it has all of them there |
| `button "Delete" in dialog "Trash"` | the one that is part of another element |
| `windowbutton "Close"` | one of the buttons of the window itself: Close, Minimize, Maximize or Restore. They, and the menu bar of a Mac, are found only with their role |

- The window in front is the one that gets the keys, with its open menus, lists and dialogs. What was started from a
  shell can be on the screen without being that one, and then `switch to` helps.
- What is scrolled out of view is there as well. [Conditions](#conditions) and `read` count it. `click`, `turn`,
  `fill`, `type` and `choose` take what can be seen, and if nothing that matches can be seen, they scroll to what
  does. With `all` they take every one, and scroll to those that cannot be seen. Only `find`, `drag` and `capture` do
  not scroll, and fail with `out_of_view`. Of something that is larger than the window, such as a long text, the part
  that can be seen counts.
- `beside` is about rows. What belongs to the same entry of a list, or to the same row of a table, comes first. Only
  if nothing of that matches, it is what lies at the same height, whether it belongs to a table or not. What is in an
  entry is beside that entry too: `checkbox beside listitem "Milk"`. A bar that lies over a row is not in it, and the
  tabs of a browser are in no row of the page.
- `in` is about all that stands before it: in `button "Remove" beside text "tea.txt" in list "Today"`, both the
  button and the text are in that list.
- While a page asks something in a dialog, many browsers do not tell what else is on the page. It is still there. So
  nothing is called missing or gone then, unless it was looked for in that dialog: `click … if exists`, `if`, `assert`
  and `not button "Remove"` fail with `unclear` until the question is answered. `wait` goes on waiting, and
  `repeat … until` goes on with its lines, which may answer it.
- `#2` counts what `beside` and `in` have left, and only what can be seen now. So it is another one after scrolling,
  and no line scrolls to it.
- An element that something else lies on is found, but not clicked. On a page the browser is asked for that, right
  before the click, and if a bar lies on it that stays where it is, scrolling can help, so the line tries that. While a
  menu is open on a Mac, everything outside the menu is covered, because a click there only closes the menu.
- What goes or moves before the click is made is looked for once more.
- A thing that is listed twice, such as a button and the text on it, counts once.
- The windows of CapsLockX itself have no elements.

A line that needs one element fails with `ambiguous` if several match. WHICH says otherwise: `first`
and `last` take one of them, of those that can be seen if there are some, and `all` takes every one, once. `uniq`, the
only one, is what counts if you say nothing. What stands after `beside` and `in` can match several: if only one `tea.txt` has a button "Remove" in
its row, the line above means that one. It need not be in view: a name that has been scrolled away to the left still
tells the rows apart.

### Roles

The same thing has the same role on every system, and in every browser:

| Role | It is |
|---|---|
| Button, MenuButton | something to click, and one that opens a menu |
| CheckBox | also a switch, and a button that stays pressed |
| RadioButton, TabItem | one of several, of which one is on. `tab` is short for TabItem |
| PopUpButton | shows what is chosen, and opens a list to choose from |
| TextField, TextArea, ComboBox | a field with one line, with several, and with a list |
| Text, Heading, Link, Image | what stands there |
| MenuItem, ListItem, TreeItem | an entry of a menu, of a list, and of a tree |
| Row, Cell, HeaderItem | of a table. The last is the head of a column or of a row |
| Slider, Incrementor, ProgressIndicator | a number, to move, to step, and to look at |
| Dialog, Group, List, Table, Outline, TabGroup, Toolbar, MenuBar, WebArea | what holds others. An Outline is a tree, a WebArea a page |
| WindowButton | closes, enlarges or hides the window |

There are some more, and a program can have its own. `find` prints them with a capital letter, and written that way
every one is right. In small letters only a role that CapsLockX knows is: `buton` is a mistake, and not a button that
is missing. `btn`, `chkbox` and `txt` are short for Button, CheckBox and Text.

Programs do not agree about what some things are. So if the line has a name, and nothing with that name has
exactly the role, in view or not, a near one counts too. With `beside` and `in` that is about what stands there. What is called the
same elsewhere in the window has no say in it.

- Text, Heading, ListItem, Row, Cell, TreeItem and HeaderItem stand for each other. So do MenuItem and ListItem;
  Button and MenuButton; PopUpButton, ComboBox and MenuButton; TextField, TextArea and ComboBox; TabItem and
  RadioButton; CheckBox and Switch; Dialog, Sheet and Group; List, Table, Outline and Group.
- `button` and `menubutton` also find a PopUpButton, a CheckBox, a DisclosureTriangle and a HeaderItem, and `text`
  finds a Link.

After `beside`, `text "Tea"` is all of these at once. So the row of a table is found where it is a cell, also if the
same word is a text elsewhere.

Near ones count for `not` too. But a line that has once seen exactly the role goes on with that: `wait not dialog "Print"
5s` ends when the dialog is gone, also if a group is called so. If something else with that name stays, say where it
has to be gone: `wait not cell "Tea" in table "Basket" 5s`.

`text` without a name is everything that only stands there, each once: a text, a heading, an entry of a list, a cell.
What is written on a button or in a link does not count, but the texts of a card that is one large link do.
`find text beside button "Buy"` lists what is in that row, and `read last text in dialog into $why` reads what a
dialog says at its end. Entries and cells in a page are called like all that is in them: `button "Buy" in listitem
"Green tea*"` is the button of that entry.

Some programs give their fields and lists no name. If nothing at all matches, a field, a PopUpButton, a Slider or
an Incrementor without a name is called like the text in front of it, or right over it.

## Lines that look at the window

| Line | Does | It went well when |
|---|---|---|
| `find` | prints what matches and can be seen, or all that can be seen, with the app and the window. `find in dialog` prints all that is in it, and `find beside text "Tea"` all of that row. If more is out of view, the last line tells how much, and `find all` prints that too. Of a text longer than 200 characters it prints the beginning and how many more there are | something matches |
| `click` | clicks in the middle of it, `r` with the right button, `x2` for a double click. Two lines are always two single clicks | the click was made. What it did is for `wait`, `assert` or `read` to tell |
| `choose` | opens the list of a PopUpButton, ComboBox, MenuButton or menu, scrolls to the entry, clicks it. In a list that is open anyway it clicks the entry there | the list then shows the entry, if it shows one at all |
| `turn on`, `turn off` | clicks a checkbox, a switch or whatever else can be on, if it is not so already | it is so. A menu closes with the click, and then that is all that can be told |
| `fill` | replaces all that is in the field | the field has the focus and holds the text |
| `type … into` | writes behind what is in the field | the same, with what was there before it |
| `read … into` | puts into a variable what a field holds, what a list, a slider or a progress bar stands at, or `on`, `off` or `mixed` for a checkbox, a switch, a radio button, a tab or a triangle that shows more. Of anything else, also of an entry of a menu, the name. `first` and `last` take one of all that match, in view or not | it could be read as a whole |
| `scroll to` | scrolls until the element can be seen, for a picture, for `drag`, or for whoever looks on. `first` and `last` take one of all that match, in view or not | it can be seen, and stands still |
| `drag … to` | presses on the first, moves to the second, lets go | the movement was made |
| `open app` | brings a program to the front, and starts it if it does not run. It is called as in the Applications folder or the Start menu, in any case, without a star | a window of it is in front |
| `switch to` | brings a window to the front that is open on this desktop, or is in the Dock or the taskbar | it is in front |
| `capture` | writes a PNG: of the window with its open menus, of an element, of a part, or with `screen` of the display that has the window. An existing file is replaced | the file is written |
| `wait` | goes on as soon as the condition is true. A time has to be at its end. `waitfor` is the same | that happened in time |
| `assert` | goes on only if the condition is true | it is |

- `fill` and `type` never write into anything but that field. They refuse password fields, tabs, and a new
  line in a field that has only one. `read` refuses password fields too.
- Nothing is clicked or filled that is `disabled`, or `covered` by something else. Only a list of earlier entries that a
  browser shows under a field is put away first, with Esc.
- If somebody moves the pointer before a click is made, nothing is clicked: that is `interrupted`.
- One pixel of a picture is one point of `m`.
- No line waits unless it says for how long. Only `open app` gives a program 15 seconds to start, or to answer if
  it is busy, because the next line is about its window. Another time at its end counts instead.
- What a line has done has 3 seconds to show, such as the text in the field, also if the line has less time.

## Endings

They stand at the end of a line of this kind, each once, in any order. Of the blocks, `if` takes a time, and
`repeat` takes none of them.

| Ending | Means |
|---|---|
| none | The line works at once, or fails at once |
| `timeout 2s` | It is tried again until it works, for at most 2 seconds. Then it fails. The word `timeout` can be left out: `click button "Save" 2s`, `wait text "Done" 1m30s` |
| `if exists` | That there is no such element, window or program is no failure. Everything else still is: that there are several, for example, or that it is disabled |
| `if possible` | No failure ends the script, whatever it is |

- With `timeout 2s if exists` the line is skipped when nothing has come within 2 seconds.
- Also without `timeout`, what the line before has set off gets half a second: a list that closes, a window that
  still moves, a text that comes. Only then does clx-do believe that something is not there, or not so. That holds
  for conditions too, also after `until`, and for `turn` and `fill`, which do nothing if it is so already. For what
  takes longer, such as an answer of a server, write a time.
- A page shows its buttons before the program comes that says what they do. So a line that clicks or types on a
  page that is still loading waits until that is complete, for at most 3 seconds, and once for each page. Firefox on
  Windows does not tell. `find`, `read` and conditions take the page as it is. And on a page that has only just come,
  nothing is clicked or typed for 0.2 seconds, because browsers can throw that away.
- A browser that has only just started does not tell about its page at first. The first line that looks for something
  then waits up to 3 seconds for it, once in a script.
- `timeout` waits for what can change by itself: that something appears, becomes enabled, is no longer
  covered, or is the only one. For a password field, or a switch in the preferences that is off, it does not wait.
- `if exists` behind an `assert` that only asks whether something is there is a mistake: that would go on in any case.
- `if possible` does not cover what is wrong with the script itself, somebody at the mouse, and a CapsLockX
  that has ended.

**`$LAST_ERROR`** says what the last failure was, with one of the [codes](#codes), such as `not_found` or
`covered`. When the time ran out, it is the reason why it had not worked until then, not `timeout`. Every line of
[the table above](#lines-that-look-at-the-window) that works makes it empty, and so it is at the start. `if`, `repeat`,
`let`, `print`, keys and the pointer leave it as it is. Only clx-do sets it, and names that begin with `LAST_` or
`CLX_` are kept for that.

```clx
click button "Update" timeout 2s if possible
if $LAST_ERROR is "covered"
  k esc
  click button "Update" if possible
end
if not $LAST_ERROR is ""
  print "no update: " $LAST_ERROR
end
```

After a `read … into $name` that was forgiven, `$name` is empty.

## Conditions

| Condition | True if |
|---|---|
| `button "Save"` | it is there, in view or not |
| `button "Save" enabled` | it is there and so. If it is not there, `assert`, `if` and `until` fail, and `wait` goes on waiting. If there are several, in view or not, it is not clear which one is meant |
| `app "Notes"` | that program is in front |
| `window "Tea*"` | the window in front has that title |
| `$name is "tea*"` | the variable holds that. It does not change while a line waits, so `wait` cannot have it, and no other line together with a time |
| `not …` | the rest is not true |
| `text "Saved" or text "Failed*"` | one of them is true, whichever it is. Each can have its own `not`, and there can be more than two. The time at the end is for all of them |

| State | Of |
|---|---|
| `on` `off` | a checkbox, a radio button, a switch, a tab, a button that stays pressed, a triangle that shows more, and an entry of a menu, which is on if it has a mark |
| `mixed` | a checkbox for several things that are not all the same |
| `selected` | a row, a file, an entry of a list |
| `enabled` `disabled` | anything. Disabled is greyed out |
| `focused` | what gets the keys, also the entry of a menu that stands out |
| `ascending` `descending` | the header of a column |
| `value "text"` | what a field holds, or what a list stands at |

- `if … timeout 3s` gives the condition so long to become true, and then takes `else`. If it asks for a state, and
  the element is still not there, it fails.
- `repeat 3` performs its lines 3 times, at most 1000 times. With `until` it looks before each time, stops as
  soon as the condition is true, and fails if it is not true at the end. So this works through a list of any length:

  ```clx
  repeat 100 until not button "Remove" beside text "*.tmp"
    click first button "Remove" beside text "*.tmp"
  end
  ```

- What the last line of a block has set off gets its half second before `until` looks. If a row takes longer to go,
  the loop would click it twice. So wait for it by its own name:

  ```clx
  repeat 100 until not button "Remove" beside text "*.tmp"
    read first text "*.tmp" beside button "Remove" into $file
    click button "Remove" beside text $file
    wait not text $file 5s
  end
  ```

- `else` can be left out. Blocks can lie in each other.

## Variables, and saying something

- `let $name = "text" $other` gives a value. `clx-do --let name=value` gives one from outside.
- `print` writes to the output of clx-do. `tell` shows a note to the user of the computer, for as long as it takes
  to read it, or until the next note. `fail` ends the script with your own words.

## Keys and pointer

These lines do not look at the window. They go to what has the focus, or to where the pointer is, and only
whether they were performed can be told.

| Line | Does |
|---|---|
| `k enter`, `k c-s-t` | taps a key, or a combination: `c` Ctrl, `s` Shift, `a` Alt or Option, `w` Win or Cmd |
| `k down x5` | taps it 5 times, at most 1000 |
| `k "text"` | types a text. A new line in it is the key Enter |
| `retype "text"` | changes the text that the last `k "text"` typed into this one, up to 256 characters of it. After another key or a click there is nothing to change |
| `commit` | from here on `retype` begins anew |
| `m 400 300`, `m +10 -5` | moves the pointer to a point, or by a distance. `m to -400 300` is for a display to the left of the main one, or above it. `hover` is the same as `m` |
| `click`, `click r x2`, `dbl` | clicks where the pointer is |
| `md`, `mu` | presses the button, and lets go, with some `m` in between |
| `drag 10 20 -> 300 20` | presses there, moves, lets go. `cur` is where the pointer is, `cur +300 0` from there |
| `scroll down 3` | turns the wheel by 3 lines, or by pixels: `scroll down 200px`. At most 100000 |
| `w 300ms` | pauses. To wait for something, use `wait` |

Keys: `enter` or `return`, `tab`, `space`, `esc` or `escape`, `backspace` or `bs`, `delete` or `del`
(the character after the cursor), `left`, `right`, `up`, `down`, `home`, `end`, `pageup` or `pgup`, `pagedown` or `pgdn`,
`insert` or `ins`, `capslock`, `f1` to `f12`, the modifiers alone as `shift`, `ctrl`, `alt`, `win` or `cmd`, and every
single character that the keyboard layout has.

- A letter is written small: `k s-a` is a capital A. A combination with minus is `k c--`.
- The character counts, not its place on the keyboard: `k c-z` undoes with every keyboard layout.
- A key that this keyboard or this system does not have is `not_supported`, such as `insert` on a Mac.

Points are as `find` prints them: the points of the display on macOS, pixels on Windows, from the upper left corner of
the main display. A point that is on no display is `no_effect`; a distance ends at the edge.

`mode=human` lets the pointer walk, and types key by key, from that line on and for this script only. `mode=god` leaves
out every pause, and `mode=normal` ends both. `speed` is another word for `mode`. `kbd=laptop` and `mousemode=trackpad` name
the hand that `human` imitates, and are what it uses anyway. `cfg mode=human` is for every script, until `cfg mode=normal`.

## Questions

They change nothing and answer with a line, most of them in JSON.

| Question | Answer |
|---|---|
| `? caps` | what works on this system, what the user allows, and the version of this language |
| `? tree`, `? tree all` | what `find` reads, and with `all` also what is out of view |
| `? ocr`, `? ocr X Y WIDTH HEIGHT` | the texts that can be seen in the window, or in a part of it |
| `? pos`, `? mode`, `? ping` | where the pointer is, how it moves, and which CapsLockX runs |

`? capture`, `? call`, `? hit` and `? ready` are for clx-do itself: `capture`, `clx-do --listen` and `click` are easier.

## Codes

A line that fails has one of these. They keep their meaning; the text that comes with them can change.

| Code | Meaning |
|---|---|
| `not_found` | nothing in the front window matches, or no program and no window on this desktop is called so. After `assert app` and `assert window`: another one is in front |
| `out_of_view` | it is there, but nobody can see it. `find`, `drag` and `capture` do not scroll, and `scroll to` before them helps. Or scrolling did not bring it up |
| `ambiguous` | several match, and it is not clear which one is meant |
| `unclear` | it was not found, but not all could be read: a dialog hides the rest of the page, the window has more in it than one look can take, the program does not answer, or the browser has not told about its page yet. Or only a part of a text could be read |
| `no_window` | no window that can be read is in front. Or that window, or what is under the pointer, belongs to a program that runs as administrator, and CapsLockX does not |
| `timeout` | the time ran out, or the tries of `repeat … until` |
| `not_true` | what an `assert` says of something that is there is not so |
| `disabled` | it is there, but greyed out |
| `covered` | something else lies on it |
| `refused` | clx-do never does that: passwords, a text that would leave its field |
| `no_effect` | it was tried, and did not work |
| `interrupted` | somebody used the mouse meanwhile |
| `locked` | the screen is locked |
| `not_allowed` | the user has not switched that on in the preferences of CapsLockX |
| `no_permission` | the system does not let CapsLockX do it |
| `not_supported` | this system, this version or this element cannot do it |
| `bad_line` | not written correctly |
| `skipped` | not done, because a line before it failed |
| `not_running` | CapsLockX is not running |
| `lost` | the connection to CapsLockX ended |
| `failed` | `fail`, and anything else |

## Running it

| Call | Does |
|---|---|
| `clx-do 'LINE' 'LINE'` | each argument is a line |
| `clx-do -f FILE` | the lines of a file |
| `clx-do -` | lines from stdin, each performed when it comes, up to the first that fails |
| `clx-do -i` | a prompt for people. A failure costs only its line |
| `clx-do --json …` | one JSON object for each statement, up to the first that fails, each on a line of its own. A block is one statement |
| `clx-do --json -` | a line in, an object out. After a failure every line gets `skipped`, until the line `resume` |
| `clx-do --check …` | only looks whether every line is written correctly, and does nothing. For that CapsLockX need not run |
| `clx-do --listen "name"` | waits for the user to press CLX+M, and then writes a line. With `--json` that is an object with `ok`, `event`, which is `clx+m`, `at`, the time of the call, and `app` and `window` in front |

The exit status is 0 if all went well, 1 for a failure, 2 if CapsLockX does not run, 3 if the time or the tries ran
out, and 64 for a line that is not written correctly.

Every object has `line`, `ok` and `ms`, the time that it took. For a block, `line` is that of its `end`. It is 0 if
no line is meant, for example when CapsLockX does not run, and `ms` is 0 for what was not performed. The others are
there only if there is something to say:

| Field | Is |
|---|---|
| `code`, `why` | the code of the failure, and the reason for people |
| `cause` | after `timeout`: the code of the last look |
| `at` | the line within a block that failed |
| `last_error` | the code of a failure that was forgiven. `ok` is `true` then |
| `elements` | what was found, clicked, filled or read. Each has `role`, `name`, `x` and `y` where a click on it goes, `frame` as x, y, width and height, and `nth`, `value`, `on`, `mixed`, `sort`, `selected`, `disabled`, `focused`, `secret`, `covered` and `by` where they apply. What is out of view has `out_of_view: true` and no place |
| `app`, `window` | what is in front, after `find` alone and after `capture` |
| `out_of_view` | after `find`: how many more match that one has to scroll to |
| `partial` | not all of the window was read |
| `value` | what `read` has read |
| `out` | what was printed |
| `data` | the answer to a question |
| `file`, `frame` | of a picture: where it is, and what it shows |
| `open` | the line belongs to a block that is still open |

## What programs do not tell

CapsLockX knows only what a program tells about its window. Some tell less than others:

| Program | Does not tell | Instead |
|---|---|---|
| Chrome on macOS, the Finder | how a list is sorted | look at the first row |
| Firefox on Windows | that a field has several lines, so `fill` refuses a new line there | `click` it, then `k "text"` |
| Firefox on Windows | that a page is still loading | `wait` for something that only the page itself puts there |
| Firefox on macOS | that something is a dialog, if it was open before the first line looked. What is behind it then counts as missing | name what is in it without `in dialog` |
| Chrome and Edge on Windows | the spaces between the parts of an entry: `listitem "Tea3 $Buy"` | `listitem "Tea*"`, or `text "Tea"` |
| Chrome and Edge on macOS | where something is that is out of view. clx finds that out from the texts, but not for pictures that go across several columns | `scroll to` it before a line with `beside` |
| Command Prompt, PowerShell on Windows | that a window of the terminal is theirs, so `open app` opens one more each time | `switch to window "*Command Prompt*"` |
| Lists that load more while one scrolls | what is not loaded yet | `repeat 20 until text "tea.txt"`, with `scroll down 5` and `w 200ms` in it |
| Games, drawings, and programs that draw everything themselves | what is in them | `? ocr` for texts, `capture` for a picture, and points |

## What a version promises

This is version 1. A later version adds words, lines, codes and fields. It does not change what a line means that was
right before, so a script that works with version 1 works with every later one. What a program shows, and how it calls
its buttons, is not part of that.

A script that has lines of a newer version is refused with `bad_line`, before anything is done.
