# Privacy

CapsLockX sees every key you press, because that is how it finds its own keys. This page says what it does with them, what it stores, and what it sends. It describes version 2.1.0.

**In short**

- There is no telemetry: no statistics, no crash reports, no account. Nobody counts how you use CapsLockX.
- Keys, mouse and window functions send nothing.
- What you type is not stored, with two exceptions: a log for developers on Windows, which is off by default, and the code of a single key in the log on a Mac when CapsLockX was slow to handle it.
- Voice, chat and agent are different. They store and send more. Only the files for the Mac have them.

The source code is open, so you can check every sentence here: [github.com/snolab/CapsLockX](https://github.com/snolab/CapsLockX).

## What is sent

| What you use | What leaves your computer | To whom |
|---|---|---|
| Keys, mouse, windows, desktops | nothing | – |
| Preferences on Windows | if the older settings window opens: a question for the newest version number | GitHub |
| Mac app and `.dmg`, first start without [otoji](https://github.com/snomiao/otoji) | a request for speech models, a download of about 1 GB | GitHub, Hugging Face |
| `V`, voice input | nothing with the default settings. Your speech is turned into text on your Mac. | – |
| `V` with a cloud service chosen in otoji, or with `GEMINI_API_KEY` set | your text or your voice, and possibly text from the front window | the service you chose, or Google |
| `B`, chat | the question goes to Ollama on your own Mac. **The answer is read aloud. Its text goes to a cloud voice first, so it leaves your Mac.** | Google (Microsoft is asked next, but refuses at the moment) |
| `B`, when the model wants to look something up | search words, or a request for a web page | DuckDuckGo, that website |
| `clx agent` | your task, text from the front window and a small picture of the whole screen, again at each step | Google |
| `clx observe` | pictures of your screen | Google |
| Chat with the old AutoHotkey program (1.x) | your question, and what you selected, copied, captured or said | the server of this project |

All editions ask your own computer at the start whether a local model is running. This request does not leave the computer.

Do not use `clx agent` or `clx observe` while something secret is on the screen.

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
| `~/.capslockx/voice` | recordings and transcripts from voice input |
| `~/Library/Application Support/otoji` | sound and text from otoji, if it is installed |
| `~/Library/Caches/capslockx` | speech models |
| the log file | messages, with window titles, dictated text and sometimes the code of a single key among them. New at each start. |
| `~/Library/Logs/CapsLockX` | the same messages, if CapsLockX starts at login |
| other temporary files | transcripts, text from the front window, spoken answers, pictures from `clx observe` and `clx ocr`. macOS removes them after some days or at a restart. |
| the folder `tmp` next to the program | what `clx agent` did |

### Linux

Nothing. Messages appear only in the terminal.

## Before you share a log

Versions up to 2.2.0-beta.3 write your settings into the log when you save them, API keys included. So:

- Do not send a log to anybody and do not attach it to an issue before you have looked through it.
- If you have shared such a log, create a new API key at your provider and delete the old one.

## How to delete it

Quit CapsLockX first.

**Windows**, in PowerShell:

```powershell
Remove-Item -Recurse "$env:APPDATA\CapsLockX"
Remove-Item "$env:TEMP\capslockx_*.log", "$env:LOCALAPPDATA\CapsLockX\crash.log"
```

**macOS**, in Terminal. This also deletes your recordings:

```bash
rm -rf ~/Library/Application\ Support/CapsLockX ~/.capslockx ~/Library/Caches/capslockx ~/Library/Logs/CapsLockX
```

Then restart the Mac. That removes the temporary files and the old log.

otoji keeps its own data. Delete `~/Library/Application Support/otoji` if you do not use it any more.

To remove the program too, see [Installation](installation.md#uninstall).

## How to keep more to yourself

- Do not need voice and chat? On a Mac with an Apple chip, take the `.tar.gz`, which has neither. The `.dmg` has the voice part and downloads its speech models too.
- `clx agent` and `clx observe` are in every file for the Mac. They send nothing until you run them.
- Do not press `B` if the answers must stay on your Mac.
- Do not enter API keys in Preferences if you do not need them.
- Close windows with secrets before you use `V`, `B` or `clx agent`.
