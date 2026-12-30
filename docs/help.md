# Help

Find the heading that says what you see, and do the steps below it. If nothing here helps, open an [issue](https://github.com/snolab/CapsLockX/issues) and say which system and which version you have.

## Keys hang or do strange things: stop CapsLockX

First tap `CapsLock` once. CLX mode may be locked, and a tap ends it. If that does not help, end the program.

**Windows**

1. Right-click the CapsLockX icon next to the clock and choose **Quit**.
2. No icon? Press Ctrl+Shift+Esc for the Task Manager and end `clx.exe` with the mouse. If Windows refuses, start the Task Manager as administrator.
3. With a 2.2 beta you can also open a terminal as administrator and run `clx unstick`. It stops a CapsLockX that hangs and still holds your keys.
4. A key is still dead after that? Restart the computer.

**macOS**

1. Click the CapsLockX icon in the menu bar and choose **Quit CapsLockX**.
2. No icon? Open the app Activity Monitor with the mouse, choose `clx` and end it.
3. From another computer, if Remote Login is on: `pkill clx` over SSH.

**Linux**

1. Press `Ctrl+C` in the terminal where `clx` runs.
2. From another terminal or over SSH: `pkill clx`. The keyboard works again as soon as the program is gone.

CapsLockX comes back at the next login if "Launch at Login" is on. Switch that off before you quit.

## The Mac is locked and the keyboard does not work

This can happen if CapsLockX is started again while the screen is locked and Caps Lock is on. You then cannot type your password.

- **To get back in:** if Remote Login is on, log in from another computer over SSH and run `pkill clx`. If not, hold the power button until the Mac switches off, and start it again. Work that is not saved is lost.
- **To avoid it:** do not start or restart CapsLockX while the screen is locked. Switch Caps Lock off before you lock the Mac.

## CapsLock is dead after CapsLockX has ended (macOS)

While CapsLockX runs, macOS sends another key instead of CapsLock. A normal quit takes this back. After a crash, or if you ended the program by force, it stays.

- Start CapsLockX and quit it from its menu, or restart the Mac.

The same helps if you switched CapsLock off as a trigger in Preferences: quit CapsLockX and start it again.

## Space types spaces instead of an action

- Press the second key sooner. Space waits only 0.2 seconds. `CapsLock` has no such limit, so begin with that.
- Press Space first, then Shift, Ctrl, Alt or Cmd. In the other order, the key goes to the system on purpose.

If Space starts actions while you write quickly, switch Space off in Preferences and use only `CapsLock`.

## CapsLockX does not start on a Mac

- **macOS says that it cannot check the app:** open System Settings → Privacy & Security, scroll down and choose **Open Anyway**. [Installation](installation.md#macos) says why.
- **Nothing happens at all:** version 2.1.0 needed a library from Homebrew. Install the newest version, it does not.

## Permission given, but nothing works

This is about macOS. The permission belongs to one exact build of CapsLockX. After an update, the switch in the list can be on and still belong to the old build.

1. Open System Settings → Privacy & Security → Accessibility. On macOS 27 the page has [another name](installation.md#permissions).
2. Choose the CapsLockX entry and remove it with the **–** button. Switching it off and on is not enough.
3. Quit CapsLockX and start it again. Give the permission when macOS asks.

On macOS 27.3 and later, "Choose Apps" is not enough for a keyboard tool. It needs the full permission.

If CapsLockX works everywhere except in one place: macOS hides the keyboard from all other programs while a password field is active. This is normal.

## Windows Defender removed CapsLockX

A program that reads and presses keys can look like a virus to a scanner, and CapsLockX has no paid signing certificate yet.

1. Make sure that your file came from the [releases page](https://github.com/snolab/CapsLockX/releases). If it came from anywhere else, let Defender delete it.
2. Open Windows Security → Virus & threat protection → Protection history, choose the entry, then **Restore** or **Allow**.
3. Please report the false alarm to [Microsoft](https://www.microsoft.com/en-us/wdsi/filesubmission), so that it stops for everybody.

Do not switch Defender off, and do not exclude whole folders.

## CapsLockX does nothing in one window (Windows)

Some windows run as administrator, for example the Task Manager or a terminal that you started as administrator. Windows hides the keyboard from normal programs while such a window is in front.

- Click another window, or start CapsLockX as administrator too.

## Digits, Esc and punctuation do not work (Linux)

This is a fault of the Linux version up to 2.2.0-beta.8. These keys come back when you end CapsLockX. There is no setting for it.

## A script or an AI agent can do nothing

`clx-do` says why. The usual reasons:

- "… is off for programs": open Preferences and tick what it may do, under **Agents and scripts**. Everything there is off until you tick it. Version 2.1.2 has no `clx-do`, and in 2.2.0-beta.4 to 2.2.0-beta.8 there is only the box for reading, and typing is always allowed.
- "clx runs as administrator" (Windows): start the script in a terminal that runs as administrator too.
- "the screen is locked": nothing is typed or read then.
- "this program may not connect to clx": some agents run their commands in a sandbox. Let yours run `clx-do` outside of it.

`clx-do "? caps"` lists what works on your system and what you have allowed. Up to 2.2.0-beta.8 it does not know this line.

## Voice, chat or agent does nothing

Voice and chat exist only on the Mac. Take the app from the `.pkg` or `.zip` file, the other files have only some of them. Each part needs something else.

| Key or command | Needs |
|---|---|
| `V` | the program [otoji](https://github.com/snomiao/otoji). If it is missing, `V` offers to install it: press `V` again while the offer is shown, or use Preferences → Voice. |
| `B` | [Ollama](https://ollama.com), installed and running. Keys of cloud services in Preferences are not used for it. |
| `M` | an AI agent of your own that can run commands, such as Claude Code or Codex. If none is connected, `M` shows how to do that, on the Mac and on Windows. Up to 2.2.0-beta.8 it shows a message only. |

**`V` types nothing?**

- "The microphone gives no sound": allow CapsLockX under **System Settings → Privacy & Security → Microphone**. After an update you may have to allow it again.
- Hold `V` while you speak. A short tap only shows subtitles.
- A very quick tap does nothing? Let go of `V` before Space. The other way round it counts as a letter that you typed.
- You have an otoji already, and `V` still offers to install one? It needs otoji 0.2.6 or later. Yours stays as it is, the new one goes into a folder of CapsLockX.
- `V` says that there is a newer otoji? After an update CapsLockX offers the otoji that goes with it, a download of about 14 MB. Press `V` again to install it. If you do not, or have no network, the older one stays in use until CapsLockX starts again.
- The download of otoji does not work in your network? `npm install -g otoji` installs the same program. Then run `otoji --version` once, so that CapsLockX can find it. If your Node.js comes from nvm or fnm, also run `mkdir -p ~/.local/bin && ln -s "$(command -v otoji)" ~/.local/bin/`. The speech model still comes from github.com.

**No subtitles of a video or a call?** `V` hears only the microphone. Up to 2.1.0 it also heard what the Mac plays; otoji cannot do that yet.

**To stop an agent**, use the keys of the agent, such as `Esc` or `Ctrl+C` in its terminal. **Turn Off clx-do** in the menu of the CapsLockX icon also helps: then no program can click, type or read the screen until you tick it again in Preferences.

## Where the logs are

| System | File |
|---|---|
| Windows | `%LOCALAPPDATA%\CapsLockX\crash.log`, `%TEMP%\capslockx_*.log` |
| macOS | `~/Library/Logs/CapsLockX`, if CapsLockX starts at login |
| Linux | none, the messages are in the terminal |

Look through a log before you send it to anybody. It can hold your settings with the API keys, and text from your windows. [Privacy](privacy.md) says more.
