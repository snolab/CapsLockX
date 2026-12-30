# Keys

This page lists the keys of CapsLockX 2.x, with a column for each system. It describes version 2.1.2, the newest stable release. "Not yet" means that the code has it, but no release. "Since 2.2 beta" means the key is only in the [pre-releases](https://github.com/snolab/CapsLockX/releases), which have files for macOS since 2.2.0-beta.4.

For the AutoHotkey program (1.x, Windows) see the [1.x guide](README.en.md).

![The keyboard with CapsLockX functions](keyboard-layout.svg)

The picture shows all functions. Not all of them work on every system, see the tables below.

## The two triggers

Hold a trigger, press a second key, and an action runs. There are two triggers, `CapsLock` and `Space`. Tap one of them alone and it does its normal job.

**Start with CapsLock.** Hold it as long as you like, it waits for the second key.

**Space is quicker to reach, but it needs the second key within 0.2 seconds.** After that, Space types spaces as usual. Once the first action has run, you can hold Space as long as you like. If you type very fast, Space can start an action that you did not want. You can switch Space off in Preferences.

**The trigger goes down first, then Shift, Ctrl, Alt or Cmd.** If Shift is already down when you press Space, the system gets a normal Shift+Space, so your input method and shortcuts keep working.

**Both triggers together:** hold `CapsLock` and `Space`, and the number row becomes F1 to F12. Press both and let go to lock CLX mode: the action keys then work without a trigger. Tap either trigger to leave.

In the tables, "yes" means that it works, and "–" means that it does not. All keys are pressed while a trigger is held, unless the table says something else.

## Cursor and editing

| Key | Action | Windows | macOS | Linux |
|---|---|---|---|---|
| `H` `J` `K` `L` | left, down, up, right | yes | yes | yes |
| `Y` | Home (start of the line) | yes | see below | yes |
| `O` | End (end of the line) | yes | see below | yes |
| `U` | Page Down | yes | yes | yes |
| `I` | Page Up | yes | yes | yes |
| `G` | Enter | yes | yes | yes |
| `T` | Delete (the character after the cursor) | yes | yes | yes |
| `N` / `P` | Tab / Shift+Tab | yes | yes | yes |
| `Enter` | new line below this one, wherever the cursor is in the line | yes | see below | yes |
| `Backspace` | delete the whole line | yes | **do not use**, see below | yes |

Hold Shift as well to select text: trigger, then Shift, then `H J K L`.

**Words:** hold Ctrl as well (Windows, Linux) or Option (macOS), then `H` or `L`.

**Start and end of the line on a Mac:** in Apple's own text fields, such as Notes or Mail, Home and End only scroll. Use the trigger with Cmd and `H` or `L` there. `Enter` with a trigger splits the line there.

**Backspace on a Mac:** do not press it while a trigger is held. In the same text fields it can delete everything after the cursor. Cmd+Z brings the text back.

## Mouse

| Key | Action | Windows | macOS | Linux |
|---|---|---|---|---|
| `W` `A` `S` `D` | move the pointer, faster the longer you hold | yes | yes | yes |
| `E` | left click, hold it to drag | yes | click only; drag and double click are not reliable | yes |
| `Q` | right click | yes | yes | yes |
| `R` / `F` | scroll up / down | yes | yes | too fast |
| Shift + `R` / `F` | scroll sideways | yes | yes | too fast |
| Shift + `W` `A` `S` `D` | move in small steps | yes | yes | yes |
| `R` and `F` together | middle click | – | yes | yes |

## Windows and desktops

| Key | Action | Windows | macOS | Linux |
|---|---|---|---|---|
| `Z` | next window, Shift: previous window | yes | yes | – |
| `C` | arrange the windows in a stack | yes | yes | – |
| Shift + `C` | arrange the windows side by side | yes | yes | – |
| Alt + `C` | swap what `C` and Shift + `C` do | since 2.2 beta | since 2.2 beta | – |
| `X` | close the tab (Ctrl+W or Cmd+W) | yes | yes | yes |
| Shift + `X` | close the window | yes | same as `X` | – |
| Ctrl + Alt + `X` | end the program | yes | quits the app (Cmd+Q) | – |
| `1` to `9`, `0` | go to virtual desktop 1 to 10 | yes | not yet | – |
| Shift + `1` to `9`, `0` | take the window along to that desktop | yes | not yet | – |
| left Ctrl, Alt and Shift together, twice quickly, no trigger | send the window behind the others, for example to leave a full-screen remote desktop | since 2.2 beta | – | – |

`Z` goes through all windows of the desktop. After the last one it goes on to the next desktop, and from the last desktop back to the first. On a Mac it takes one display after the other and skips desktops without a window. No release for the Mac does this yet. There `Z` goes through the windows of all displays from top to bottom, and then starts again on the same desktop.

The numbers on a Mac: desktops that are missing are added, so with three desktops `5` adds two. A full-screen app has no number. With several displays all of them switch, and one with fewer desktops shows its last. macOS can change the order of the desktops by itself. To keep the numbers, turn off "Automatically rearrange Spaces based on most recent use" in System Settings → Desktop & Dock.

With several displays, and to get to a full-screen app, a Mac needs the system shortcuts "Move left a space" and "Move right a space" (Ctrl+← and Ctrl+→). They are on by default.

On Windows these keys also work without a trigger while the Alt+Tab window list is open: `W A S D` to choose, `X` to close.

## Function keys and media

| Key | Action | Windows | macOS | Linux |
|---|---|---|---|---|
| `CapsLock` and `Space` held, then `1` to `0`, `-`, `=` | F1 to F12 | yes | yes | yes |
| `F5` or `\` | play or pause | yes | – | yes |
| `F6` or `[` | previous track | yes | – | yes |
| `F7` or `]` | next track | yes | – | yes |
| `F8` | stop | yes | – | yes |
| `F9` / `F10` | louder / quieter | yes | – | yes |
| `F11` | sound off or on | yes | – | yes |

A held Shift, Ctrl or Alt is added to the F-key on Windows and Linux: `CapsLock`, `Space`, `Alt` and `4` is Alt+F4. On a Mac it is not added.

After an F-key, CLX mode stays locked when both triggers come up. Tap one of them to leave it.

## Voice and AI

| Key | Action | Windows | macOS | Linux |
|---|---|---|---|---|
| `V` | voice input | – | hold it to type what you say, tap it for live subtitles. It needs [otoji](https://github.com/snomiao/otoji) and offers to install it | – |
| `B` | chat with a local model | – | needs [Ollama](https://ollama.com) | – |
| Shift + `B` | delete the chat history | – | yes | – |
| `M` | call your own [AI agent](README.md#your-own-agent-spacem) | shows how to connect one if there is none; not in a release yet | the same | – |
| Shift + `M` | show how to connect an agent | not in a release yet | not in a release yet | – |

On a Mac, take the app from the `.pkg` or `.zip` file for `V` and `B`. The `.tar.gz` has no voice and no chat, and in the `.dmg` the chat cannot ask for your question. More in [Overview](README.md).

## CapsLockX itself

| Key | Action | Windows | macOS | Linux |
|---|---|---|---|---|
| `,` | open Preferences | yes | yes | – |
| `/` | show or hide the key map | – | yes | – |
| `.` | restart CapsLockX | yes | – | – |
| `Esc`, no trigger | close the chat window | yes | yes | – |
| Ctrl + Cmd + Shift + `T`, no trigger | switch between light and dark | – | yes | – |
| `=` / `-` | calculate the selected text as JavaScript | since 2.2 beta | since 2.2 beta | – |

## Linux: read this first

The Linux version is experimental. Up to 2.2.0-beta.8, digits, `Esc` and punctuation keys cannot be typed while it runs. See [Installation](installation.md#linux).
