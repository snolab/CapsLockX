# Privacy

CapsLockX sees every key you press, because that is how it finds its own keys. This page says what it does with them, what it stores, and what it sends. It describes version 2.1.2.

**In short**

- There is no telemetry: no statistics, no crash reports, no account. Nobody counts how you use CapsLockX.
- Keys, mouse and window functions send nothing.
- What you type is not stored, with two exceptions: a log for developers on Windows, which is off by default, and the code of a single key in the log on a Mac when CapsLockX was slow to handle it.
- Voice and chat are different. They store and send more. Only the files for the Mac have them.
- An AI agent of yours that uses CapsLockX sees what you allow it to see, and sends that to its own service.

The source code is open, so you can check every sentence here: [github.com/snolab/CapsLockX](https://github.com/snolab/CapsLockX).

## What is sent

| What you use | What leaves your computer | To whom |
|---|---|---|
| Keys, mouse, windows, desktops | nothing | – |
| Preferences on Windows | if the older settings window opens: a question for the newest version number | GitHub |
| `V`, when you let it install [otoji](https://github.com/snomiao/otoji) | a request for the program and its speech model, a download of about 180 MB | npm, GitHub |
| `V`, voice input | nothing with the default settings. Your speech is turned into text on your Mac. | – |
| `V` with a cloud service chosen in otoji, or with `GEMINI_API_KEY` set | your text or your voice, and possibly text from the front window | the service you chose, or Google |
| `B`, chat | the question goes to Ollama on your own Mac. **The answer is read aloud. Its text goes to a cloud voice first, so it leaves your Mac.** | Google (Microsoft is asked next, but refuses at the moment) |
| `B`, when the model wants to look something up | search words, or a request for a web page | DuckDuckGo, that website |
| `M` or `clx-do` with an AI agent of yours | CapsLockX itself sends nothing. The agent gets the texts and pictures that you have allowed. | the service of your agent |
| `clx agent`, up to 2.2.0-beta.8 | your task, text from the front window and a small picture of the whole screen, again at each step | Google |
| `clx observe`, up to 2.2.0-beta.8 | pictures of your screen | Google |
| Chat with the old AutoHotkey program (1.x) | your question, and what you selected, copied, captured or said | the server of this project |

All editions ask your own computer at the start whether a local model is running. This request does not leave the computer.

Do not let an agent look while something secret is on the screen.

## What is stored

Everything stays until you delete it, unless the table says something else.

### Windows

| Where | What |
|---|---|
| `%APPDATA%\CapsLockX` | your settings |
| `%LOCALAPPDATA%\CapsLockX` | the program, and `crash.log` with error messages |
| `%TEMP%\capslockx_*.log` | messages about the keyboard, desktops and updates. If you set `CLX_DEBUG=1`, this log holds **every key you press**. |

### macOS

| Where | What |
|---|---|
| `~/Library/Application Support/CapsLockX` | your settings with your **API keys as plain text**, and `brainstorm_history.json` with your chats, only if you tick "Keep histories" |
| `~/Library/Application Support/otoji` | recordings and transcripts of what is said while you hold `V` or the live subtitles are on, and for up to 4 seconds more. otoji keeps them, also those of single sentences. After that it writes nothing down. The microphone closes 30 seconds after the last use, or after the last text if that comes later. |
| `~/.cache/otoji` | the speech model of otoji |
| `~/Library/Application Support/CapsLockX/otoji` | the otoji that CapsLockX has installed |
| `~/.capslockx/voice` | recordings and transcripts from versions up to 2.1.0 |
| `~/Library/Caches/capslockx` | speech models of versions up to 2.1.0. Nothing needs them any more. |
| the log file | messages, with window titles, dictated text and sometimes the code of a single key among them. New at each start. |
| `~/Library/Logs/CapsLockX` | the same messages, if CapsLockX starts at login |
| other temporary files | transcripts, text from the front window, spoken answers, and pictures from `clx observe` up to 2.2.0-beta.8. macOS removes them after some days or at a restart. |
| the folder `tmp` next to the program | what `clx agent` did, up to 2.2.0-beta.8 |

### Linux

Nothing. Messages appear only in the terminal.

## Before you share a log

Versions up to 2.1.1, and the pre-releases 2.2.0-beta.0 to beta.3, write your settings into the log when you save them, API keys included. So:

- Do not send a log to anybody and do not attach it to an issue before you have looked through it.
- If you have shared such a log, create a new API key at your provider and delete the old one.

## How to delete it

Quit CapsLockX first.

**Windows**, in PowerShell:

```powershell
Remove-Item -Recurse "$env:APPDATA\CapsLockX"
Remove-Item "$env:TEMP\capslockx_*.log", "$env:LOCALAPPDATA\CapsLockX\crash.log"
```

**macOS**, in Terminal. This also deletes the recordings of versions up to 2.1.0:

```bash
rm -rf ~/Library/Application\ Support/CapsLockX ~/.capslockx ~/Library/Caches/capslockx ~/Library/Logs/CapsLockX
```

Then restart the Mac. That removes the temporary files and the old log.

The newer recordings and the speech model belong to otoji. To delete them too:

```bash
rm -rf ~/Library/Application\ Support/otoji ~/.cache/otoji
```

To remove the program too, see [Installation](installation.md#uninstall).

## How to keep more to yourself

- Do not need voice and chat? On a Mac with an Apple chip, take the `.tar.gz`, which has neither. The other files download the voice part only when you say yes to it.
- Do not press `B` if the answers must stay on your Mac.
- Do not enter API keys in Preferences if you do not need them.
- Close windows with secrets before you use `V` or `B`, or call an agent with `M`.
- The boxes under **Agents and scripts** in Preferences are for programs of yours that use `clx-do`, for example an AI agent. While one is ticked, every program that you run can type and click, read the names and texts in the front window, or take pictures of it. The last box lets it see everything on the screen. CapsLockX keeps no picture, but the program that asked for it can keep it or send it, as an AI agent does. Each picture shows an orange frame for a moment. While one of the first three is ticked, the icon of CapsLockX has an orange dot. Version 2.1.2 has no `clx-do`. 2.2.0-beta.4 to 2.2.0-beta.8 have only the box for reading, and every program can type and click.
