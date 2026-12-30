# Changelog

All notable changes to this project will be documented in this file. See [standard-version](https://github.com/conventional-changelog/standard-version) for commit guidelines.

## CapsLockX 2.x

CapsLockX 2.x is a new program, written in Rust, for Windows, macOS and Linux. The AutoHotkey program ended with 1.35.0. The 2.x entries are written by hand; everything before them comes from the commit messages.

### Not released yet

- **You decide what programs may do:** `clx-do` types, clicks and reads the screen for scripts and AI agents only after you have ticked it in Preferences, under "Agents and scripts". In 2.2.0-beta.4 to beta.8 every program could type and click, so tick it once if you use that. While one of the first three boxes is ticked, the icon has an orange dot, and the menu can turn all of it off. While the screen of a Mac or of Windows is locked, nothing is typed or read.
- **`clx-do 'capture to "a.png"'`:** a picture of the front window, of one element, or of a part, for scripts and AI agents. It has its own box in Preferences, and pictures of the whole screen another one. An orange frame shows each time what was taken. `? ocr` now sees only the front window too, unless that last box is ticked. On macOS and Windows.
- **`M` calls your own AI agent:** CapsLock+M or Space+M tells Claude Code, Codex, or any other agent that can run commands to look at what you have in front of you. If none waits for that, a window shows what to give to your agent, and what it may do. The agent hears you with `clx-do --listen`, which prints a line each time, for a script of yours too. On macOS and Windows.
- **Removed on macOS:** `clx agent` and `clx observe`, which sent the screen to Google Gemini, and `clx dino`. Your own agent does that now, with `clx-do`.
- **`clx-do --json`:** one JSON object for each line, with a code that says why something failed, and `clx-do --json -` to write a line and read its result, in turn. `clx-do --skill` prints a short guide to give to an AI agent, and `clx-do '? caps'` tells what works and what is allowed. `clx --help` mentions all of it.
- **The clx language, version 1:** the lines of `clx-do` are now defined on [one page](docs/clx-lang/language.md), which `clx-do --language` prints. What works with version 1 will work with later ones. The same lines work on macOS and Windows, because the same thing has the same name and role on both, and in Safari, Chrome, Edge and Firefox.
- **`clx-do`, new lines:** `choose "Large" in popupbutton "Size"`, `turn on checkbox "…"`, `scroll to` something that is out of view, `drag` one thing to another, `open app "Notes"`, `switch to window "Tea*"`, `find all`, and `button "Delete" in dialog "Trash"`. A condition can name one of several things, `wait text "Saved" or text "Failed*" 10s`, and a name can have a variable in it, `link "Page " $n`.
- **`clx-do`, when something goes wrong:** a line works at once or fails at once. Every line that looks at the window can end in a time, `timeout 2s` or only `2s` or `1m30s`, which tries it until it works, in `if exists`, which passes over what is not there, and in the new `if possible`, which passes over every failure. After those two, `$LAST_ERROR` has the reason. `wait` has no time of its own any more: write `wait text "Saved*" 5s`.
- **`clx-do`, also what is out of view:** conditions and `read` look at the whole page, and a line that clicks, types or chooses scrolls by itself, also `click all`. So `repeat 100 until not button "Archive"` works through a list of any length. `beside` tells rows apart also by a name that has been scrolled away. What clx cannot see it does not call missing: while a page asks something in a dialog, browsers hide the rest of the page, and then the line fails with `unclear`.
- **`clx-do`, clicks in web pages:** right before the click clx asks the browser what is at that place. If something else is there, such as a question about cookies or a bar that stays while the page scrolls, nothing is clicked, and the line says what it is. What moves away or is made anew right before the click is looked for again. On a page that is still loading a line waits until that is complete, for at most 3 seconds, because its buttons may do nothing before. And a page that has only just come gets 0.2 seconds, because Firefox throws away what is clicked sooner.
- **`clx-do`, forms in web pages:** a list of earlier entries that the browser opens under a field, and that lies on the next button, is put away before the click.
- **`clx-do`, very long pages:** a look takes in up to 40,000 things and 6 seconds, so also the longest articles and manuals are read whole. They take one to three seconds for each look.
- **`clx-do` on Windows:** a click, a drag or the wheel over a program that runs as administrator fails with the reason if CapsLockX does not run as one too. Windows throws them away without a word. `click` is the main button also for those who have exchanged the two mouse buttons.
- **`clx-do`, keys:** `k c-z` is the key with that character on every keyboard layout, and `k c--` is Ctrl and minus. `k` types and refuses the same on macOS and Windows.
- **`clx-do`:** a failed line ends every script, also one that has only keys and pointer lines, and one that comes on stdin. A wrong word, key or point in a file or in the arguments is found before anything is done.
- **macOS and Linux:** `clx-do` comes with CapsLockX there too.
- **Fixed on Linux:** digits, `Esc` and punctuation keys work while CapsLockX runs, and scrolling is no longer 48 times too fast.
- **Fixed on Windows:** a settings file with a mistake in it, for example after an edit by hand, was replaced when you changed something in Preferences, and what was in it was lost, API keys too. Now nothing is saved, and Preferences say why.
- **Fixed:** `clx` with a word that it does not know, such as `clx version`, no longer starts CapsLockX again. On Windows `clx --help` is shown in the terminal.
- **`clx-do`:** finds elements by role and name, clicks them, types into fields, waits, asserts, and has `if` and `repeat`. `clx-do --help` shows how. On macOS and Windows.
- **`clx-do`:** variables (`let`, `read … into $x`, `--let`), `type "text" into` a field to add to it, `beside` for something in the same row, and 'single quotes' for shells that drop double ones.
- **Windows:** `clx-do.exe` comes with CapsLockX, and `? tree` and `? ocr` work after "Let clx-do read the screen" is on in the preferences.
- **`clx-do --mode human`:** moves, clicks, scrolls and now also types like a hand, for one script only. `cfg mode=human` still is for all, and types like a hand too.
- **`clx-do -i`:** a prompt to try out one line after the other. The manual, with examples that run in the page, is at <https://capslockx.com/clx-lang/>.
- **Windows:** a new line in typed or dictated text is now sent as the Enter key, because browsers ignored it. In a chat this can send the message. On macOS that is so for `clx-do`, and dictated text is as before.
- **Fixed on macOS:** trigger + `E` twice in a row is a double click for every program.
- **`clx-do --hud "text" -- command`:** keeps a "hands off" panel on the screen while the command runs. On macOS and Windows.
- **Fixed on macOS:** saving Preferences no longer resets the settings that the page does not show. The menu bar icon no longer takes more memory with each press of a trigger, and `Z` no longer writes window titles into the log.
- **macOS:** `Z` goes through the windows of one display after the other, then on to the next desktop, and from the last desktop back to the first. Desktops without a window are skipped.
- **macOS:** trigger + `1` to `9` and `0` goes to that desktop, and with Shift the window comes along. Desktops that are missing are added. With one display, going from one desktop to another takes about half a second instead of one second for each desktop on the way, also for `Z`.
- **macOS:** the first line of the menu says whether the keys work, and "Troubleshooting…" what to do if not. If macOS refuses the keyboard hook, CapsLockX keeps trying and no longer ends.
- **Fixed on macOS:** a capital letter typed with the right Shift key no longer stops Space from working as a trigger. The same happened after another program had sent a shortcut.
- **macOS:** otoji's icon no longer comes when CapsLockX starts. It comes when you use voice input or open its settings, and goes 30 seconds after a voice note has ended. It stays if you started otoji yourself, and one that an older CapsLockX has started stays until you quit it.
- **Fixed on macOS:** `Z` no longer starts again too early when a window has a bubble such as "Restore pages?", and `C` leaves bubbles, find bars and dialogs where they are.
- **Fixed for Intel Macs, not tried on one yet:** the chat window and the key map should no longer end the program.
- **Fixed:** the web search of the chat also works with Chinese and Japanese words.

### [2.1.2](https://github.com/snolab/CapsLockX/releases/tag/v2.1.2) (2026-12-30)

Faster voice input on macOS, and API keys stay out of the log. Almost nothing changes on Windows and Linux.

- **macOS:** the text of a long dictation comes much sooner. Two minutes of speech took about two more minutes before they were typed, now it is about 7 seconds (measured on one Mac). It needs otoji 0.2.7. If CapsLockX has installed an older one, `V` offers the new one, a download of about 14 MB; if you do not want it, the older one stays in use. An otoji that you have installed yourself is not changed, so update it yourself.
- **Fixed:** API keys are no longer written into the log. On macOS, saving the Preferences wrote all of them there, and a failed request to Gemini showed the key. If you have shared the log or a picture of such an error, replace the key.

### [2.1.1](https://github.com/snolab/CapsLockX/releases/tag/v2.1.1) (2026-12-29)

A repair of 2.1.0. Most of it is about voice input on macOS.

- **macOS:** CapsLockX loads no speech model itself any more. Up to 2.1.0 it did at every start when [otoji](https://github.com/snomiao/otoji) was missing, and took about 2.4 GB of memory, even if you never used voice input.
- **macOS:** if otoji is missing, `V` offers to install it. Press `V` again while the offer is shown, or use the button in Preferences. The download is about 180 MB, or 14 MB if an older CapsLockX has already got the speech model.
- **macOS:** a held `V` types what you say for everybody. Without otoji it only showed subtitles.
- **macOS:** the microphone closes 30 seconds after the last use, or after the last text if that comes later, and when CapsLockX ends. In that time nothing more is written down, except for up to 4 seconds after live subtitles.
- **macOS:** there are no subtitles of what the Mac plays, such as a video or a call, for the time being. otoji hears only the microphone so far.
- **Fixed on macOS:** letting go of `V` before anything was recognized no longer switches the subtitles on, and no longer leaves a "." in your text. After a double tap, the next tap ends everything. Words of less than a second are typed too.
- **Fixed on macOS:** the panel of `V` is always on the screen where you work, also with a second display.
- **Fixed:** you can let go of the two keys in any order. When Space or CapsLock was up before `V`, the microphone stayed on (macOS). On Windows and macOS, a key that was still held then repeated in your text. Only in a very quick tap on `Space+V`, let go of `V` first: the other way round it counts as a letter that you typed.
- **Fixed:** a word that ends in `v`, with a quick Space after it, no longer starts a voice note, which opened the microphone (macOS). On all systems the app now also gets the release of the last letter before a quick Space.
- **Fixed on macOS:** a held key no longer repeats without end in a password field.
- **macOS:** the files no longer need `brew install openssl@3`.
- **macOS:** the app needs macOS 13.4 or later. Until now it said 12, which was wrong.

### [2.2.0-beta.4](https://github.com/snolab/CapsLockX/releases/tag/v2.2.0-beta.4) (2026-12-28)

A pre-release for Windows, macOS and Linux, and the first 2.2 beta with macOS files. It also has everything of beta.0 to beta.3.

- **macOS:** a setup window leads you through both permissions, and opens again after macOS restarts CapsLockX.
- **New program `clx-do`:** sends key and mouse commands to the CapsLockX that is running, and reads the screen on macOS. See [clx-do](docs/dev/clx-do.md).
- **macOS:** reading text from the screen, for voice input and `clx-do`, finds Chinese and Japanese.
- **macOS:** the calculator keys `=` and `-` and the command `clx plugin`. On Windows they came with beta.1.
- **Fixed:** API keys are no longer written into the logs. On macOS a held key no longer repeats without end in a password field, and typed text no longer picks up a held shortcut key.
- **macOS:** the files no longer need `brew install openssl@3`.
- **macOS:** the app needs macOS 13.4 or later. Until now it said 12, which was wrong.
- **Fixed on Linux:** the `.deb` starts on Ubuntu 24.04 again.
- **Fixed:** the one-line install scripts work again. They install the newest version, pre-releases included. See [One-line install](docs/installation.md#one-line-install).

### 2.2 beta (2.2.0-beta.0 to beta.3, 2026-12-18 to 2026-12-20)

Pre-releases for Windows and Linux; beta.0 is only for Linux. There are no macOS files. What is listed here is in no stable release.

- **Windows:** select a calculation and press trigger + `=` or trigger + `-`, and the result takes its place. If the selected text ends in `=`, trigger + `=` keeps it and adds the result after it.
- **Windows:** your own scripts. A line in `%APPDATA%\CapsLockX\bindings.clx` starts a `.js` file or a program when you type a word such as `#dpw#`.
- **Windows:** `Z` goes through the windows of all virtual desktops, and trigger + `Alt` + `C` changes what `C` and `Shift` + `C` do.
- **Windows:** press left Ctrl, Alt and Shift together twice to get out of a full-screen remote desktop.
- **Windows:** the portable version is one file, there is a box "Run as administrator" in Preferences, and `clx quit` and `clx unstick` help when keys hang.
- **Fixed on Windows:** CapsLockX finds out that Windows has dropped its keyboard hook and starts a new one (beta.3). A key that was let go unseen no longer moves the pointer or the windows for ever.

### [2.1.0](https://github.com/snolab/CapsLockX/releases/tag/v2.1.0) (2026-09-14)

The first stable release of 2.x, for Windows, macOS and Linux. There was no stable 2.0.0: only a tag from 2026-03-02 has this name.

New since 1.x:

- **macOS and Linux.** Linux is experimental: digits, `Esc` and punctuation keys cannot be typed while it runs.
- **Function keys:** hold `CapsLock` and `Space` together, and the number row is F1 to F12.
- **macOS:** voice input with [otoji](https://github.com/snomiao/otoji), a chat with a local model, and `clx agent`. They need the `.pkg` or the `.zip`. Ctrl+Cmd+Shift+T switches between light and dark.
- **Windows and macOS:** a new Preferences window, and a box for the start at login.
- **macOS and Linux:** `R` and `F` together are the middle mouse button.

New since 2.0.0-beta.5: the function keys, the start at login, the light and dark key, the middle button and the new Preferences window on Windows. Shift with `H J K L` selects text on Windows, and the keys for virtual desktops work again there.

Not in 2.x: the modules for single programs such as OneNote and Anki. They are only in 1.x, which is no longer developed.

Known problem: the macOS files need `brew install openssl@3`.

### 2.0.0-beta.1 to beta.5 (2026-03-25 to 2026-07-03)

Pre-releases of the new program.

- **beta.1:** the first files for all three systems.
- **beta.2:** speed settings.
- **beta.3:** the key map on the screen (`/`). Voice and AI became an extra part, and the Windows and Linux files do not have it since then.
- **beta.4:** the first macOS app, as `.pkg` and `.zip`.
- **beta.5:** Windows and Linux only.

## [1.35.0](https://github.com/snolab/CapsLockX/compare/v1.34.12...v1.35.0) (2025-10-21)

### Features

- add OneNote enhancement module with various functionalities ([7ffa3a6](https://github.com/snolab/CapsLockX/commit/7ffa3a6a1b39d46dc7327cb39383b36e035886ab))
- **App-OneNote2019.ahk:** add OneNote2019日记启动 function to enhance note-taking capabilities ([f1afe7a](https://github.com/snolab/CapsLockX/commit/f1afe7a1f6c8ce0338bad3c9361c1b0139cc0a5c))
- **App-OneNote2019.ahk:** enhance OneNote diary startup function to handle existing OneNote window and create new notes if necessary ([42ee8a7](https://github.com/snolab/CapsLockX/commit/42ee8a7a4e551b0ac0af3a66f4b38ed92ce22cbf))
- **App-OneNote2019.ahk:** update script for OneNote 2019 with new features and enhancements ([3b040ec](https://github.com/snolab/CapsLockX/commit/3b040ecea21696dbca366bc29f5e9d01b64be282))
- **locales:** add English language file for localization support ([c0c9d62](https://github.com/snolab/CapsLockX/commit/c0c9d62f5c065e2fddeee0fbb11d6d7cd7e872fb))
- **VirtualDesktop:** Add desktop index tracking and navigation functions ([0114f6c](https://github.com/snolab/CapsLockX/commit/0114f6c9cf9c6eb858d00ae67c2fffe0dde475db))
- **WindowManager:** swap stacked and side-by-side window arrangement keybindings ([55bbc22](https://github.com/snolab/CapsLockX/commit/55bbc227fb668702b763852c6e89600f54f86fb9))

### Bug Fixes

- **App-AnkiEnhanced.ahk:** update window active check to support new Anki window class for better compatibility with future versions ([0a6aea1](https://github.com/snolab/CapsLockX/commit/0a6aea1ccb04f3e662ab49d566a9ded1f8bd7e13))
- **Brainstorm:** Improve system proxy support ([fe2373f](https://github.com/snolab/CapsLockX/commit/fe2373f0a0fa9546000e58e4fe16109a15d02caf))
- **CapsLockX:** clipstack ([796411b](https://github.com/snolab/CapsLockX/commit/796411b14411c8d140df776ff3ce12105bc89c40))
- **capslockx:** dont show modulefile msgbox on laun ([6828f2b](https://github.com/snolab/CapsLockX/commit/6828f2bf6c8af896654a567aadb64fd9b607e8ba))
- **CapsLockX:** i18n ([b2ad108](https://github.com/snolab/CapsLockX/commit/b2ad108d8599558f00d39a601081ee83e8b29599))
- **CapsLockX:** ok ([3e4784b](https://github.com/snolab/CapsLockX/commit/3e4784b55d14e4c962d5fb6d0b1f0effe5987a7e))
- **CapsLockX:** remove ctrlalti ([ade9b3b](https://github.com/snolab/CapsLockX/commit/ade9b3b1cb9e201d5a8f56c6e788724f2b2e717e))
- **CapsLockX:** update lang ([6b85af6](https://github.com/snolab/CapsLockX/commit/6b85af685f841d82a32dc0cfb3c43ce0edcf5065))
- **capslockx:** wm ([3eec444](https://github.com/snolab/CapsLockX/commit/3eec44470ce2941a317200611391f77b579d3e3b))
- correct window arrangement calculations in ArrangeWindowsStacked function ([95219a8](https://github.com/snolab/CapsLockX/commit/95219a8827d351e8c3bd521d1a794137ba41e311))
- **DevTools:** todo winget ([06e4db9](https://github.com/snolab/CapsLockX/commit/06e4db9211f51d59ef5f437f1596189bcac36942))
- **evalnode:** support nvm ([136a51a](https://github.com/snolab/CapsLockX/commit/136a51a3def4c0b383139954a41e314ec0554688))
- **Modules:** remove debug hotkey ([b2123a8](https://github.com/snolab/CapsLockX/commit/b2123a8cef7f0a1962818b1d3f81d1849946a612))
- update OneNote module reference in README ([6c364c2](https://github.com/snolab/CapsLockX/commit/6c364c2e1898d4a3436dc888cc2bdad786ff798a))
- winmanager-transparen ([0847dac](https://github.com/snolab/CapsLockX/commit/0847dac7cbd589b74929c410bd24b9c7ed5f9134))

### [1.34.12](https://github.com/snolab/CapsLockX/compare/v1.34.11...v1.34.12) (2025-02-24)

### Bug Fixes

- **brainstorm:** esc to stop streaming ([e22f61c](https://github.com/snolab/CapsLockX/commit/e22f61c8b494c96ed807b712768ed2b8a871a984))
- **CapsLockX:** add types bun ([165e401](https://github.com/snolab/CapsLockX/commit/165e40182fb483f89e0ec215349da805a8c7cb51))
- **CapsLockX:** misc ([d0c6d08](https://github.com/snolab/CapsLockX/commit/d0c6d08adada50e75cd0bcd98f33dc8318e836cf))
- **CapsLockX:** npm upgrade ([165bdb6](https://github.com/snolab/CapsLockX/commit/165bdb6446ba407003a29e678b1bfdca732bb23a))
- **CapsLockX:** prompt update ([e8b7178](https://github.com/snolab/CapsLockX/commit/e8b71784a7b2232eec2812e8c8acbfe2a64e31e1))
- **capslockx:** ts ([ac0c03f](https://github.com/snolab/CapsLockX/commit/ac0c03f45082881df2d7ec5b7cb3608dd8c4a444))
- **CapsLockX:** update author ([c45e13c](https://github.com/snolab/CapsLockX/commit/c45e13cfbdb0823ec5693bf96e34d59f989af02f))
- **CapsLockX:** use key as default lang ([d58d9a6](https://github.com/snolab/CapsLockX/commit/d58d9a6074dd7cda9b517f895545240ca521115c))
- **i18n:** get keyboard lang ([029e70b](https://github.com/snolab/CapsLockX/commit/029e70b64f68a66cb2ea5cbb65308a9180415315))
- remove golang pkg ([12e8b1f](https://github.com/snolab/CapsLockX/commit/12e8b1fb3874453aa1508890a586d1b890249e8d))
- **settings:** add ButtonLanguageSwitchWindow for ([0a5f8b6](https://github.com/snolab/CapsLockX/commit/0a5f8b6bac89b683082948952880fb0c4744baa9))
- **virtual-desktop:** switch win10 bug ([8912a66](https://github.com/snolab/CapsLockX/commit/8912a664325f6df57371fa0773ca08aaf8a216b6))
- **window-manager:** play-pause on alt-tab view ([856ddf6](https://github.com/snolab/CapsLockX/commit/856ddf672d54b1e7bbadc7a6bd2d7df3cd2c69ed))

### [1.34.11](https://github.com/snolab/CapsLockX/compare/v1.34.8...v1.34.11) (2024-12-30)

### Bug Fixes

- **brainstorm:** use temp dir ([14ce615](https://github.com/snolab/CapsLockX/commit/14ce615c03dace8ee4b19a91208b461c9cf25346))
- **CapsLockX:** auto ([bbc07b0](https://github.com/snolab/CapsLockX/commit/bbc07b0b845aa43351e80656c44d9b7ae3b16c04))
- **CapsLockX:** i18n optimize prompt ([bb8ff36](https://github.com/snolab/CapsLockX/commit/bb8ff36a29ef71790b4cf10408949a0ef03a75ef))
- **CapsLockX:** ignore translation error ([4033e82](https://github.com/snolab/CapsLockX/commit/4033e8230a90c0124bf0fd0a84bf3d79778f6772))
- **CapsLockX:** optimize i18n prompt ([7fc238b](https://github.com/snolab/CapsLockX/commit/7fc238ba690b5a15eb7183c6446da9bdc141c3c6))
- **capslockx:** update link ([a535bcb](https://github.com/snolab/CapsLockX/commit/a535bcbb17459455ea2d54962cdc6565b81c2da7))
- **capslockx:** versioning ([5881b05](https://github.com/snolab/CapsLockX/commit/5881b05e5a8e3a8c6d89b5c716ba299643cf9638))

### [1.34.10](https://github.com/snolab/CapsLockX/compare/v1.34.8...v1.34.10) (2024-12-30)

### Bug Fixes

- **brainstorm:** use temp dir ([14ce615](https://github.com/snolab/CapsLockX/commit/14ce615c03dace8ee4b19a91208b461c9cf25346))
- **CapsLockX:** auto ([bbc07b0](https://github.com/snolab/CapsLockX/commit/bbc07b0b845aa43351e80656c44d9b7ae3b16c04))
- **CapsLockX:** i18n optimize prompt ([bb8ff36](https://github.com/snolab/CapsLockX/commit/bb8ff36a29ef71790b4cf10408949a0ef03a75ef))
- **CapsLockX:** ignore translation error ([4033e82](https://github.com/snolab/CapsLockX/commit/4033e8230a90c0124bf0fd0a84bf3d79778f6772))
- **CapsLockX:** optimize i18n prompt ([7fc238b](https://github.com/snolab/CapsLockX/commit/7fc238ba690b5a15eb7183c6446da9bdc141c3c6))
- **capslockx:** update link ([a535bcb](https://github.com/snolab/CapsLockX/commit/a535bcbb17459455ea2d54962cdc6565b81c2da7))
- **capslockx:** versioning ([5881b05](https://github.com/snolab/CapsLockX/commit/5881b05e5a8e3a8c6d89b5c716ba299643cf9638))

### [1.34.9](https://github.com/snolab/CapsLockX/compare/v1.34.8...v1.34.9) (2024-12-30)

### Bug Fixes

- **brainstorm:** use temp dir ([14ce615](https://github.com/snolab/CapsLockX/commit/14ce615c03dace8ee4b19a91208b461c9cf25346))
- **CapsLockX:** i18n optimize prompt ([bb8ff36](https://github.com/snolab/CapsLockX/commit/bb8ff36a29ef71790b4cf10408949a0ef03a75ef))
- **CapsLockX:** ignore translation error ([4033e82](https://github.com/snolab/CapsLockX/commit/4033e8230a90c0124bf0fd0a84bf3d79778f6772))
- **capslockx:** update link ([a535bcb](https://github.com/snolab/CapsLockX/commit/a535bcbb17459455ea2d54962cdc6565b81c2da7))
- **capslockx:** versioning ([5881b05](https://github.com/snolab/CapsLockX/commit/5881b05e5a8e3a8c6d89b5c716ba299643cf9638))

### [1.34.8](https://github.com/snolab/CapsLockX/compare/v1.34.7...v1.34.8) (2024-11-21)

### Bug Fixes

- **Lib:** dir ([28dafc2](https://github.com/snolab/CapsLockX/commit/28dafc2c0bf0cef866d28969588710f6b4b08be9))
- **Lib:** dir ([d38cfbe](https://github.com/snolab/CapsLockX/commit/d38cfbe2b89d72e92d937087c5abbfe7674c087d))

### [1.34.7](https://github.com/snolab/CapsLockX/compare/v1.34.6...v1.34.7) (2024-11-21)

### [1.34.6](https://github.com/snolab/CapsLockX/compare/v1.34.5...v1.34.6) (2024-11-18)

### [1.34.5](https://github.com/snolab/CapsLockX/compare/v1.34.4...v1.34.5) (2024-11-03)

### Bug Fixes

- **CapsLockX:** windowmanager in side monitor ([d0bfe2c](https://github.com/snolab/CapsLockX/commit/d0bfe2ca4bc8c09a91a41f98fe2e1e3a47f98917))

### [1.34.4](https://github.com/snolab/CapsLockX/compare/v1.34.3...v1.34.4) (2024-11-02)

### Bug Fixes

- **Lib:** lib ([187f7bb](https://github.com/snolab/CapsLockX/commit/187f7bb2a80a6aaa2b53eb11d2d257fa6a9a4d6b))
- **Modules:** brainstorm bug ([ea13c9c](https://github.com/snolab/CapsLockX/commit/ea13c9c9a60b20fd7c77cfb2825cae56e20bc145))
- **Modules:** windowmanager ([61ca5e5](https://github.com/snolab/CapsLockX/commit/61ca5e5485907821fc4b285048aca66a1fb67d2c))

### [1.34.3](https://github.com/snolab/CapsLockX/compare/v1.34.2...v1.34.3) (2024-08-22)

### Bug Fixes

- **brainstorm:** remember lastquestion ([4aaf3d0](https://github.com/snolab/CapsLockX/commit/4aaf3d046b231c8057b68a76d81b1945ba346321))
- **capslockx:** add todo ([3fd14ca](https://github.com/snolab/CapsLockX/commit/3fd14caba69b047d637bac455b125252c5a1c85b))
- **CapsLockX:** supress brainstorm error, fix turno ([35d6de1](https://github.com/snolab/CapsLockX/commit/35d6de182125d1db4ae9dea5097b70650c4831f7))
- **Modules:** remove sleep ([f8ea129](https://github.com/snolab/CapsLockX/commit/f8ea129f960fc13f50a6f655ee3d2195a19b2702))

### [1.34.2](https://github.com/snolab/CapsLockX/compare/v1.34.1...v1.34.2) (2024-05-29)

### [1.34.1](https://github.com/snolab/CapsLockX/compare/v1.34.0...v1.34.1) (2024-05-29)

### Bug Fixes

- **capslockx:** misc format ([6c9635c](https://github.com/snolab/CapsLockX/commit/6c9635ca802d501f5ad8dfdc78db35219b74b512))
- **Modules:** i18n ([7afacd2](https://github.com/snolab/CapsLockX/commit/7afacd29ea2a8838b61fd3785648b936c936a5c2))

## [1.34.0](https://github.com/snolab/CapsLockX/compare/v1.33.2...v1.34.0) (2024-05-24)

### Features

- **CapsLockX:** virtual desktop for win11 ([75f2cde](https://github.com/snolab/CapsLockX/commit/75f2cdef5754af78f138ed009e829b255ef318a0))

### Bug Fixes

- **91-english-version:** en readme ([fa8862b](https://github.com/snolab/CapsLockX/commit/fa8862b0303efcb7e43e1e2222c9949a10874d8d))
- **91-english-version:** stage ([36e8243](https://github.com/snolab/CapsLockX/commit/36e824380462bd396d2179da90a8f1e701316fc2))
- **93-issue:** add vars ([7ea6450](https://github.com/snolab/CapsLockX/commit/7ea645097f435e423637025496f669c223a8440a))
- **brainstorm:** heat up ([a04a0cf](https://github.com/snolab/CapsLockX/commit/a04a0cf795321921187953823903e1c928cbddc5))
- **CapsLockX:** brainstorm logic ([b58d0fd](https://github.com/snolab/CapsLockX/commit/b58d0fd5288b092aec97a5fc97672f35212dae3c))
- **capslockx:** cfg dir ([5bb72c1](https://github.com/snolab/CapsLockX/commit/5bb72c183499606d13ee31713464fba2dc2fd751))
- **capslockx:** docsmouse ([e45b9c1](https://github.com/snolab/CapsLockX/commit/e45b9c113353f0b939705d7e578d28ac9a1cfcf2))
- **capslockx:** en ([ba858c5](https://github.com/snolab/CapsLockX/commit/ba858c5571b954cae8339e423b24a2374a5df67d))
- **CapsLockX:** en module help ([32ab8bd](https://github.com/snolab/CapsLockX/commit/32ab8bdab399a80258019942945b6ebf439ccbdf))
- **CapsLockX:** format ([b37401d](https://github.com/snolab/CapsLockX/commit/b37401d0f1580e3a932eb51464a5c713a98e231c))
- **capslockx:** i18n setup ([5ac5047](https://github.com/snolab/CapsLockX/commit/5ac5047bd4ad5c8205c402af8711aeb8c4611dd1))
- **capslockx:** initial locales ([68b61e8](https://github.com/snolab/CapsLockX/commit/68b61e811404967b0bb58e377905e5f3094a42b9))
- **capslockx:** initial-langs ([38335b9](https://github.com/snolab/CapsLockX/commit/38335b96f8c4adaaae78960ace27177915a607bb))
- **capslockx:** lang codes ([bb79216](https://github.com/snolab/CapsLockX/commit/bb7921651d076324641fa2a980c7650f5c4fce58))
- **capslockx:** not default start ([d538603](https://github.com/snolab/CapsLockX/commit/d538603c4f538902e1389638694964367bfb4d21))
- **CapsLockX:** remove pnpm ([791262d](https://github.com/snolab/CapsLockX/commit/791262d65f2aa7ffe9696ec7533890e0b1a69e98))
- **capslockx:** tr error ([c70b891](https://github.com/snolab/CapsLockX/commit/c70b8919ab38f4951b26263cef3b19175f618ea4))
- **capslockx:** xflymsg ([6052549](https://github.com/snolab/CapsLockX/commit/605254966310d0c0f57138a54383ca39ff8760c7))
- **ifly:** click pos ([ce71b54](https://github.com/snolab/CapsLockX/commit/ce71b549a2852f990d29e4022845cb9dda3a352c))
- **main:** echo off in startup ([2f60891](https://github.com/snolab/CapsLockX/commit/2f6089149c1360aad5c03082163d5e920f0f9d92))
- **main:** qinjinwei ([112d671](https://github.com/snolab/CapsLockX/commit/112d6712e97582e1dbc396cc614cfd4dfdfe5c19))
- **main:** update readme ([ce5169a](https://github.com/snolab/CapsLockX/commit/ce5169aacba147d048048ae7244b72fe5874eaef))
- **Modules:** example lang ([0ef49e2](https://github.com/snolab/CapsLockX/commit/0ef49e2600a66ef0baf34a144e5cca9e3d68a5ff))

### [1.33.2](https://github.com/snolab/CapsLockX/compare/v1.33.1...v1.33.2) (2024-01-06)

### Bug Fixes

- **workflows:** v4 checkout ([57ca621](https://github.com/snolab/CapsLockX/commit/57ca6211eace4731c469d5bd5a249c22f342e1f6))

### [1.33.1](https://github.com/snolab/CapsLockX/compare/v1.33.0...v1.33.1) (2024-01-06)

### Bug Fixes

- **capslockx:** remove keysender ([0988dfe](https://github.com/snolab/CapsLockX/commit/0988dfe679361fe83ec31fba752fbff1c368d073))

## [1.33.0](https://github.com/snolab/CapsLockX/compare/v1.32.5...v1.33.0) (2024-01-06)

### Features

- **Modules:** Brainstorm ([b5320bf](https://github.com/snolab/CapsLockX/commit/b5320bfd7fed5e12e25e5d59962e953ed3b54f61))

### Bug Fixes

- **capslockx:** pnpm publish ([6631cc9](https://github.com/snolab/CapsLockX/commit/6631cc9019e7633fe6ede8fde292cfcdf1bf88a1))

### [1.32.5](https://github.com/snolab/CapsLockX/compare/v1.32.4...v1.32.5) (2024-01-04)

### Bug Fixes

- anki control update ([6e67e85](https://github.com/snolab/CapsLockX/commit/6e67e852ca52009e09b96cb3e8f01d58a47e70f3))
- **capslockx:** brainstorm ([eb3cf50](https://github.com/snolab/CapsLockX/commit/eb3cf50c341f1e66a9a4504a372bd7e2f58864d1))
- **capslockx:** readme ([5ae1b1c](https://github.com/snolab/CapsLockX/commit/5ae1b1cb30b53fd03e05b2f0d2ad6eb63e4ceee9))
- **Core:** reduce file changes ([e9d6140](https://github.com/snolab/CapsLockX/commit/e9d6140b1f65ea56eaa3775664def85059bf9cdb))
- **docs:** contri ([76ff39b](https://github.com/snolab/CapsLockX/commit/76ff39b01ec1c47f871a4ea813928e5f0301090e))
- **docs:** donate update ([c1d1e49](https://github.com/snolab/CapsLockX/commit/c1d1e49a9e98ecf855fbc7b515366eb1a3c9d590))
- **Modules:** brainstorm ([3153210](https://github.com/snolab/CapsLockX/commit/31532108172b1b37bc67feddbaec1d86b56fbe19))
- remove chat.ts ([32bbed4](https://github.com/snolab/CapsLockX/commit/32bbed46186fc598e931fbe01a67d4c9a9f03ef4))
- settings reload ([1e2c347](https://github.com/snolab/CapsLockX/commit/1e2c347babd8f69f6fab8f53737af56804bfda8e))
- Update CLX-WindowManager hotkeys and comments ([631c0f5](https://github.com/snolab/CapsLockX/commit/631c0f55e72a698494e52802bd3244fac07d37b8))

### [1.32.4](https://github.com/snolab/CapsLockX/compare/v1.32.3...v1.32.4) (2023-11-26)

### Bug Fixes

- **Modules:** ifly update ([3b37021](https://github.com/snolab/CapsLockX/commit/3b370218a8b5c295d441797d671bada933e3c52b))

### [1.32.3](https://github.com/snolab/CapsLockX/compare/v1.32.2...v1.32.3) (2023-11-23)

### Bug Fixes

- **capslockx:** chat upgrae ([484dc9f](https://github.com/snolab/CapsLockX/commit/484dc9f5f1fd23294a109fe8cc13d7d0c3e71bec))
- **capslockx:** dep ([13db936](https://github.com/snolab/CapsLockX/commit/13db93656680a9a135c420eed2dd03b34244b006))
- **capslockx:** scroll horizonal ([560481b](https://github.com/snolab/CapsLockX/commit/560481bfad26cb1e12880b2cf39e92a475a84004))
- **DevTools:** chat api ([e4310d0](https://github.com/snolab/CapsLockX/commit/e4310d08ea63ca1af50a7f5f2e70f3f92b45ce9f))
- **DevTools:** chat base ([ec83723](https://github.com/snolab/CapsLockX/commit/ec83723a73e53bf8f192a2ff80e9a4ad8a876c4c))
- **DevTools:** update openai ([8819b8f](https://github.com/snolab/CapsLockX/commit/8819b8f09782b37f1c0a703dc51dd8429dc2c59c))
- **docs:** en ([26cc65e](https://github.com/snolab/CapsLockX/commit/26cc65eb9b77685e80e294f13caaa8614a9a8a72))
- **Modules:** en ([37b4711](https://github.com/snolab/CapsLockX/commit/37b4711f7de47291bb6334b2c7988f9362da364e))
- **Modules:** en ([30e4101](https://github.com/snolab/CapsLockX/commit/30e410130428e06a6996a5eb14ddd04aa8c849a7))
- **workflows:** choco install ([266cabc](https://github.com/snolab/CapsLockX/commit/266cabc67214e021660860b3dbf11b881a5031b5))

### [1.32.2](https://github.com/snolab/CapsLockX/compare/v1.32.1...v1.32.2) (2023-08-26)

### Bug Fixes

- **capslockx:** lower ([d78b4c7](https://github.com/snolab/CapsLockX/commit/d78b4c7165ff37e89da37bac9bbf6630c424df02))
- **Modules:** dd ([0bbff4b](https://github.com/snolab/CapsLockX/commit/0bbff4b9e236da1e20dc26f363dcdcc494faabc3))
- **Modules:** dd ([501f16e](https://github.com/snolab/CapsLockX/commit/501f16efbf3c63c6cfdc2110175a3f587b5583a2))
- **Modules:** dpw ([e67c8e6](https://github.com/snolab/CapsLockX/commit/e67c8e63631ce0db9da9cd3b0ff69b922a730cc6))

### [1.32.1](https://github.com/snolab/CapsLockX/compare/v1.32.0...v1.32.1) (2023-08-16)

### Bug Fixes

- **capslockx:** chat ([576ac79](https://github.com/snolab/CapsLockX/commit/576ac799a0d697ed78b0e753af195b7a7c310d69))
- **capslockx:** clean log ([2521c02](https://github.com/snolab/CapsLockX/commit/2521c02e08fc501d727381d752b5491c41d5408a))
- **capslockx:** home ([04fd255](https://github.com/snolab/CapsLockX/commit/04fd25567338bbc1dfc99bfd25ef65002a498f3a))
- **capslockx:** log ([6dbb118](https://github.com/snolab/CapsLockX/commit/6dbb1182a3f4777199118e2bce6d27062e874d9a))
- **capslockx:** test ([59c8b52](https://github.com/snolab/CapsLockX/commit/59c8b52fe36f2d31c791a640f84b1130906aa7c2))
- **chats:** ref ([9209c63](https://github.com/snolab/CapsLockX/commit/9209c635362a3dd15a4c34f7e3ae75baa38288ce))
- **clx:** docs init ([33d467e](https://github.com/snolab/CapsLockX/commit/33d467ecb257a57fe463b147f64f3d91ce847e89))
- **Core:** br ([bff06d5](https://github.com/snolab/CapsLockX/commit/bff06d5073d69eb087a3f00d3da72990c7d7b60c))
- **DevTools:** reacttester ([f7d030b](https://github.com/snolab/CapsLockX/commit/f7d030b6c520279aa833253f0577c6eaa65672f7))
- **Modules:** node ([591a612](https://github.com/snolab/CapsLockX/commit/591a612ebb60efc9c78836c185133cc8d6fb8421))
- **Modules:** xunfei ([d2dfc10](https://github.com/snolab/CapsLockX/commit/d2dfc10ad221bb86011aed0c1216c5f220df5170))

## [1.32.0](https://github.com/snolab/CapsLockX/compare/v1.31.0...v1.32.0) (2023-06-05)

### Features

- **window:** skip topmost win while arrange ([f4f2879](https://github.com/snolab/CapsLockX/commit/f4f2879f4f5f2047d0dc2c56e3ed89c4baa60837))

### Bug Fixes

- **go:** push ([38d3145](https://github.com/snolab/CapsLockX/commit/38d3145f3fdd6f41c8467ac6ceb0848f2d7ccb19))

## [1.31.0](https://github.com/snolab/CapsLockX/compare/v1.30.5...v1.31.0) (2023-05-29)

### Features

- **mac:** go ([0d4259e](https://github.com/snolab/CapsLockX/commit/0d4259ea976a84e118e7533b79827042e40b0f02))

### Bug Fixes

- **docs:** 2023-05-12 ([1808642](https://github.com/snolab/CapsLockX/commit/180864279b2069f3b86ab3a74070136710f25b9a))
- **docs:** yu ([2126fbe](https://github.com/snolab/CapsLockX/commit/2126fbe0262598e5fd4bc9156666f6f135d35e2a))
- **go:** main ([7931959](https://github.com/snolab/CapsLockX/commit/7931959f1b28267cd7eb6b78bdcc092794a4eb2a))
- **Modules:** date ([cf36b5e](https://github.com/snolab/CapsLockX/commit/cf36b5e268ac8ab1e2a9b746dc88ff920f9b5a61))

### [1.30.5](https://github.com/snolab/CapsLockX/compare/v1.30.4...v1.30.5) (2023-04-16)

### Bug Fixes

- **AccModel:** aw ([e7a376b](https://github.com/snolab/CapsLockX/commit/e7a376b9fee8e95e01d40b3f53f77ebc4220c2bd))
- **capslockx:** cli ([9fd4500](https://github.com/snolab/CapsLockX/commit/9fd4500997ef879e5331c3a6687767d60f3e3809))

### [1.30.4](https://github.com/snolab/CapsLockX/compare/v1.30.3...v1.30.4) (2023-04-16)

### Bug Fixes

- **capslockx:** change reload key ([7a8d365](https://github.com/snolab/CapsLockX/commit/7a8d365cdd4e4cca33f329713f59f7a92d1e2b4d))
- **capslockx:** semantic release ([faee9ce](https://github.com/snolab/CapsLockX/commit/faee9ce443128e87ca67834317f8d58668596031))
- **capslockx:** tabnpm ([182ef61](https://github.com/snolab/CapsLockX/commit/182ef61c7eda45d30d4e87f5b08de4fbb42a4180))
- **docs:** nodeeval rename ([816bc4f](https://github.com/snolab/CapsLockX/commit/816bc4f83c6d97e665abc0647ccec3be2855f57b))
- ignores ([48c0f23](https://github.com/snolab/CapsLockX/commit/48c0f23985355e22202225294f4590c1fdfdb1f6))
- **Modules:** clx+np as tab ([85ac58b](https://github.com/snolab/CapsLockX/commit/85ac58b4d4cbc8203fda6cd795aafd6c203d1507))
- **Modules:** format ([5d3a508](https://github.com/snolab/CapsLockX/commit/5d3a508a473427280b4656264a5cd0d8491ca4f6))
- **nodeeval:** module ([f74e614](https://github.com/snolab/CapsLockX/commit/f74e6149d53b5d16510b1dd507f06025b1678487))
- **Tools:** rename full all screens ([b3a6ff5](https://github.com/snolab/CapsLockX/commit/b3a6ff57b98cb54bc312a4d87b948b277b61e969))
- **workflows:** comment ([a68325e](https://github.com/snolab/CapsLockX/commit/a68325e52201d692855723d411847833929d28f2))
- **workflows:** wf ([c5e6088](https://github.com/snolab/CapsLockX/commit/c5e60881e66688fd073cf9583af241c9c9e37f06))

### [1.30.3](https://github.com/snolab/CapsLockX/compare/v1.30.2...v1.30.3) (2023-01-07)

### Bug Fixes

- **Modules:** tab enhanced by [] ([2066796](https://github.com/snolab/CapsLockX/commit/20667963b0a18ef1bbe716d8c769a6edbcd3f944))
- **Modules:** tab enhanced by [] ([f3bff2e](https://github.com/snolab/CapsLockX/commit/f3bff2e719735c3e0c26483fbe1111bb3ce50e9c))

### [1.30.2](https://github.com/snolab/CapsLockX/compare/v1.30.1...v1.30.2) (2023-01-05)

### Bug Fixes

- **capslockx:** workdir ([b2a590e](https://github.com/snolab/CapsLockX/commit/b2a590e0ca877b42058c0734944fef213b6c6a67))
- **Core:** fix workdir ([2f6b9ee](https://github.com/snolab/CapsLockX/commit/2f6b9ee163d79c985d8cf58168d9796c81e89170))
- **Modules:** element ([442ef4c](https://github.com/snolab/CapsLockX/commit/442ef4c3518fc24342711d3ad83a377fb38b901d))
- **Modules:** figma ([50cf711](https://github.com/snolab/CapsLockX/commit/50cf711af5b552228ae4c4dc218fb96cc73a702f))
- **Modules:** figma inbrowser ([131d276](https://github.com/snolab/CapsLockX/commit/131d27689503e43938e1c1deda9ecccff20612f2))
- **Modules:** japanese style password (like .... incantations? ([78f125e](https://github.com/snolab/CapsLockX/commit/78f125e0954a33736e5b9668fe8bddf062bba89a))
- **Modules:** remove figma msgbox ([fc9bbb8](https://github.com/snolab/CapsLockX/commit/fc9bbb8f74add6cb971ad94ebf658df7a0e0806a))

### [1.30.1](https://github.com/snolab/CapsLockX/compare/v1.30.0...v1.30.1) (2023-01-04)

### Bug Fixes

- **Modules:** DPW, QPW, UUID ([f665811](https://github.com/snolab/CapsLockX/commit/f6658117576e71b179ec81bae8b1f2c5cd733963))

## [1.30.0](https://github.com/snolab/CapsLockX/compare/v1.29.1...v1.30.0) (2022-12-28)

### Features

- **capslockx:** branches and file renames ([456e384](https://github.com/snolab/CapsLockX/commit/456e384abfadcd96c9dc030e4d1bd857a8a09cbc))
- **capslockx:** move tab with clx+c\v and clx+n\m for windows manage ([990c1b7](https://github.com/snolab/CapsLockX/commit/990c1b7f0e7139acc0eeadfd743e89824f69285e))

### Bug Fixes

- **capslockx:** format ([65db913](https://github.com/snolab/CapsLockX/commit/65db913211c7a8f73d82227d9e23347c0e6e97ff))
- **capslockx:** format readme.md ([09174e7](https://github.com/snolab/CapsLockX/commit/09174e7cd8552b9cfcaaf5997bab569aba8fc542))
- **capslockx:** renames.. ([66c4600](https://github.com/snolab/CapsLockX/commit/66c460055da23eb2df12aa95db7ac8fd590f63e1))
- **capslockx:** update lint-staged ([39ce1d4](https://github.com/snolab/CapsLockX/commit/39ce1d408687a91a4c82485fafac786871761ac6))
- **edit-enhanced:** reverse by shift key pressed ([3e57d4e](https://github.com/snolab/CapsLockX/commit/3e57d4e75c7f73f4c8f8fd170b1b5ce70bc0a977))
- **go:** go ([d2ef990](https://github.com/snolab/CapsLockX/commit/d2ef990cf693af156488bac485e7c0b1253ce7a1))
- **go:** golang stage ([3a67fe9](https://github.com/snolab/CapsLockX/commit/3a67fe9313ced1c45484999d7aa431385b973970))
- **go:** stash ([8970c12](https://github.com/snolab/CapsLockX/commit/8970c12f50d12c79567e29f74489f47e87b379f9))
- **Modules:** onenote date 曜日 ([46fd3d8](https://github.com/snolab/CapsLockX/commit/46fd3d87ec6d1e8e1aa47ff5c37e18d2d890d8c9))

### [1.29.1](https://github.com/snolab/CapsLockX/compare/v1.29.0...v1.29.1) (2022-12-07)

## [1.29.0](https://github.com/snolab/CapsLockX/compare/v1.28.7...v1.29.0) (2022-12-07)

### Features

- **edit-enhance:** CLX+N/M to control tab ([7a677f7](https://github.com/snolab/CapsLockX/commit/7a677f7f36f4254b70230a6662927dd13e73461f))

### [1.28.7](https://github.com/snolab/CapsLockX/compare/v1.28.6...v1.28.7) (2022-11-19)

### Bug Fixes

- **capslockx:** on a{End} ([761210a](https://github.com/snolab/CapsLockX/commit/761210ab5dfc663efadb72d5d4380e5040b6abf7))
- **edit-enhance:** dead loop ([3342d9b](https://github.com/snolab/CapsLockX/commit/3342d9b935ac8390364e758e77413b0ce5ceddd1))
- **Modules:** onenote toggle todo without table conflict ([8fa0766](https://github.com/snolab/CapsLockX/commit/8fa0766e1c7e9851a72e64cadff3d59c6b553d5c))
- **Modules:** pomodoro enable ([7c3c838](https://github.com/snolab/CapsLockX/commit/7c3c83881905b4f1437e53582d5f318241645be8))

### [1.28.4](https://github.com/snolab/CapsLockX/compare/v1.28.3...v1.28.4) (2022-09-03)

### [1.28.3](https://github.com/snolab/CapsLockX/compare/v1.28.2...v1.28.3) (2022-08-26)

### [1.28.2](https://github.com/snolab/CapsLockX/compare/v1.28.1...v1.28.2) (2022-08-26)

### Bug Fixes

- anki 631 ([483687a](https://github.com/snolab/CapsLockX/commit/483687a42cca80fd8b8b29cb6b35f3e68a74b085))

### [1.28.1](https://github.com/snolab/CapsLockX/compare/v1.28.0...v1.28.1) (2022-07-17)

## [1.28.0](https://github.com/snolab/CapsLockX/compare/v1.27.0...v1.28.0) (2022-07-17)

### Features

- search today ([dcf4f86](https://github.com/snolab/CapsLockX/commit/dcf4f86e09b7d3f3ebdf2b462c954657ef10b61b))

## [1.27.0](https://github.com/snolab/CapsLockX/compare/v1.26.1...v1.27.0) (2022-07-03)

### Features

- **quickinput:** ISODateStringGenerate ([d321b99](https://github.com/snolab/CapsLockX/commit/d321b996dd9903a6a136e03742b53f52ac3fef1b))

### [1.26.1](https://github.com/snolab/CapsLockX/compare/v1.26.0...v1.26.1) (2022-06-28)

### Bug Fixes

- **onenote:** !r:: altSend(wi2) ; 视图 - 缩放到页面宽度 ([7185268](https://github.com/snolab/CapsLockX/commit/7185268cbcea507bc47cf73ff7d785dad73a1774))

## [1.26.0](https://github.com/snolab/CapsLockX/compare/v1.25.10...v1.26.0) (2022-06-26)

### Features

- **virtualdesktop:** EnsureCurrentEnviromentRule ([3618182](https://github.com/snolab/CapsLockX/commit/36181829d8821a91b11340fe9bdb10ad75d5155a))

### Bug Fixes

- **doc:** 锁定 capslockx 模式 ([b6350f3](https://github.com/snolab/CapsLockX/commit/b6350f30d8a5ca8794b34e572790bab9f3476c5e))
- **mouse:** shift to move 1px ([9b3b430](https://github.com/snolab/CapsLockX/commit/9b3b430bd746fded3addef49eda3a2913ee2a5e4))

### [1.25.10](https://github.com/snolab/CapsLockX/compare/v1.25.9...v1.25.10) (2022-05-11)

### Bug Fixes

- ] ([e1ae74f](https://github.com/snolab/CapsLockX/commit/e1ae74f994fd76eb013e2fa37be7d332e738807b))
- fix RunSilent ([c14b501](https://github.com/snolab/CapsLockX/commit/c14b5010ff5301e86d2f15c55671962438d28398))
- 在模块没有更改时不显示加载提示 ([6c188be](https://github.com/snolab/CapsLockX/commit/6c188be28b9d1054d400bedaa07655df01433b56))

### [1.25.9](https://github.com/snolab/CapsLockX/compare/v1.25.8...v1.25.9) (2022-05-01)

### Bug Fixes

- use #Include to load accmodel ([b11d2c8](https://github.com/snolab/CapsLockX/commit/b11d2c84bad68f3cc8b3986c9421d76d79ff3eda))
- 降低光标移动速度 [#43](https://github.com/snolab/CapsLockX/issues/43) ([3e05303](https://github.com/snolab/CapsLockX/commit/3e05303de770c4884c4885a072a688b2715be6a9))

### [1.25.8](https://github.com/snolab/CapsLockX/compare/v1.25.7...v1.25.8) (2022-04-20)

### [1.25.7](https://github.com/snolab/CapsLockX/compare/v1.25.6...v1.25.7) (2022-04-20)

### [1.25.6](https://github.com/snolab/CapsLockX/compare/v1.25.5...v1.25.6) (2022-04-20)

### Bug Fixes

- [#39](https://github.com/snolab/CapsLockX/issues/39) ([b8606ee](https://github.com/snolab/CapsLockX/commit/b8606eea048702f0ae3368444e0763a977c70875))

### [1.25.5](https://github.com/snolab/CapsLockX/compare/v1.25.4...v1.25.5) (2022-04-11)

### Bug Fixes

- [#31](https://github.com/snolab/CapsLockX/issues/31) ([1018ce0](https://github.com/snolab/CapsLockX/commit/1018ce0cab748c221bda8c1e14fb5de70e985f12))

### [1.25.4](https://github.com/snolab/CapsLockX/compare/v1.25.3...v1.25.4) (2022-04-08)

### Bug Fixes

- **mouse:** reduce speed with shift ([29f1363](https://github.com/snolab/CapsLockX/commit/29f1363cc0371658abc3f51cca715b36e612bde1))

### [1.25.3](https://github.com/snolab/CapsLockX/compare/v1.25.2...v1.25.3) (2022-03-16)

### Bug Fixes

- 用 SendEvent 防止把 hl 按出来 ([b67c601](https://github.com/snolab/CapsLockX/commit/b67c6010bea6368838c6c91920b48826ace5d03f))

### [1.25.2](https://github.com/snolab/CapsLockX/compare/v1.25.1...v1.25.2) (2022-03-16)

### [1.25.1](https://github.com/snolab/CapsLockX/compare/v1.25.0...v1.25.1) (2022-03-13)

## [1.25.0](https://github.com/snolab/CapsLockX/compare/v1.24.2...v1.25.0) (2022-03-13)

### Features

- | `CapsLockX + ad` | 将 WASD 切换到滚轮模式（上下左右滚动） | ([5dc5a1d](https://github.com/snolab/CapsLockX/commit/5dc5a1dd44f050cdb28633d923efec96a8f1c5d5))

### Bug Fixes

- add keywords ([cc7ed6e](https://github.com/snolab/CapsLockX/commit/cc7ed6e18ffee8d08257bda4861a845829b79a45))
- **config:** show keyboard ([7c2742d](https://github.com/snolab/CapsLockX/commit/7c2742d1d9d97cdd4a755f99d46ab38330cac99a))
- fix licenseUrl ([107e693](https://github.com/snolab/CapsLockX/commit/107e693d28a554c5b0e2243856972d7dde00efd6))
- publish only in snolab ([d7311a2](https://github.com/snolab/CapsLockX/commit/d7311a23769566f030ef32e736a4552b13a14878))
- 改为 | 全局 | `CapsLockX + ad` | 将 HJKL 键切换到滚轮模式（上下左右滚动） | ([21ca801](https://github.com/snolab/CapsLockX/commit/21ca8016b8974dc48f91c484e86e0a8e4d49a9ce))

### [1.24.2](https://github.com/snolab/CapsLockX/compare/v1.24.1...v1.24.2) (2022-03-11)

### Bug Fixes

- #if CapsLockXMode & CM_FN for esc swap ([8f56b1e](https://github.com/snolab/CapsLockX/commit/8f56b1e185cd51bd0974e78f1c1db5bfdd20c8d2))
- try fix sendmode ([c94c56a](https://github.com/snolab/CapsLockX/commit/c94c56a1c54b7ea32b6a8ba2a26e82e36e2504a8))

### [1.24.1](https://github.com/snolab/CapsLockX/compare/v1.24.0...v1.24.1) (2022-02-27)

## [1.24.0](https://github.com/snolab/CapsLockX/compare/v1.23.2...v1.24.0) (2022-02-27)

### Features

- emoji-search-in-english ([5ef8280](https://github.com/snolab/CapsLockX/commit/5ef82802de30c9db431b4f63351f6653bcc73948))

### Bug Fixes

- merge ([406b1e5](https://github.com/snolab/CapsLockX/commit/406b1e57c4a9501b6c2420bfa3bb31b2254e2f2c))
- 去掉长按锁定 CLX， 尝试增加长按显示热键提示 ([489ee64](https://github.com/snolab/CapsLockX/commit/489ee64ecdb370becfae84d3e7c97b4a49932d81))
- 行尾回车+删除整行 ([2944734](https://github.com/snolab/CapsLockX/commit/2944734df081c3768f71cb85ffa3ef05f9a1f2a6))

### [1.23.2](https://github.com/snolab/CapsLockX/compare/v1.23.1...v1.23.2) (2022-02-24)

### [1.23.1](https://github.com/snolab/CapsLockX/compare/v1.23.0...v1.23.1) (2022-02-24)

## 1.23.0 (2022-02-24)

### Features

- BlenderEnhanced ([345a9b6](https://github.com/snolab/CapsLockX/commit/345a9b694806a5ce8815651642a6e55cc9d84bb7))
- long-press to lock in CLX mode ([e9884da](https://github.com/snolab/CapsLockX/commit/e9884dadb33a86c69f0e9756eb45c6c2b0af3c9e))
- QuickTips ([f5985c7](https://github.com/snolab/CapsLockX/commit/f5985c7d62724ea100c2f1f55d83253cb62f2199))
- Win + Shift + hjkl | 在窗口之间按方向切换焦点 | ([4d7d6c0](https://github.com/snolab/CapsLockX/commit/4d7d6c067608322898a384fb7b7a87741f049bfb))
- 不折行回车 ([ab7e53b](https://github.com/snolab/CapsLockX/commit/ab7e53b85b3d83e5815c9c9539f4a03d9ceb523f))
- 优化提权询问流程、增加配置保存自动重载功能 ([25c3c63](https://github.com/snolab/CapsLockX/commit/25c3c635761fa74d256f52ed14fa81359202cdeb))
- 在托盘图标或任务栏任务上，选择退出按钮 ([4e4da34](https://github.com/snolab/CapsLockX/commit/4e4da34da7996880d82a5258c06fb5eda8eb5e17))
- 增加功能 | 双击左边 Shift+Ctrl+Alt | 最小化当前窗口（可穿透远程桌面与虚拟机） | ([6c32ac7](https://github.com/snolab/CapsLockX/commit/6c32ac789ace1127678c7fb5b97210c6f1fe25da))
- 增加定时任务 ([26e729e](https://github.com/snolab/CapsLockX/commit/26e729e711ed78a91f6f82af912af59eb1d612f0))
- 增加模块禁用配置功能于配置文件[ModuleDisable]分区 ([68a0d5c](https://github.com/snolab/CapsLockX/commit/68a0d5c08facefaaf2613980464f5a0335addce3)), closes [#27](https://github.com/snolab/CapsLockX/issues/27)
- 增加鼠标位置记忆、增加 ralt as capslockx ([4c645c9](https://github.com/snolab/CapsLockX/commit/4c645c92eb742557ef71e4bb8f94912981a1d5d4))
- 展开当前关键词的相关页面链接 ([96cfa00](https://github.com/snolab/CapsLockX/commit/96cfa00501194f84fc6c81f689e1b696c2eb7309))
- 快速窗口热键编辑 ([3836564](https://github.com/snolab/CapsLockX/commit/3836564657a5f229a186c222ae5ce27b449748f1))
- 滚轮自动滚动 ([5fbbc38](https://github.com/snolab/CapsLockX/commit/5fbbc38eef9d1ca6321d67910ddb71a830182914))
- 自动更新模块原型完成、大面积重构、配置文档优化、 ([415e7ac](https://github.com/snolab/CapsLockX/commit/415e7ace5bdd3e3acd5f034d8c7018c50c2f4a40))
- 重写时基加速模型，优化流畅度和运动帧数，实现变频稳定算法 ([3baecc9](https://github.com/snolab/CapsLockX/commit/3baecc91760e8700f0400b7f374663d77e306668))
- 鼠标模拟性能提升、引导键触发 up 问题修复 ([aecba3e](https://github.com/snolab/CapsLockX/commit/aecba3e412a3bae47d32c699de79d18083da2b7d))

### Bug Fixes

- || ([ee2687a](https://github.com/snolab/CapsLockX/commit/ee2687aa7b4f49a41a76833d9a6b67f818dfae42))
- acrobat 增强文档 ([dab9e76](https://github.com/snolab/CapsLockX/commit/dab9e76ee2270499309dff98fd818256c6c5445b))
- ActivateLastFlashWindow 键位修改 ([922664f](https://github.com/snolab/CapsLockX/commit/922664f2a67010cfa5f42630248926066d2ad230))
- add version name ([01feb10](https://github.com/snolab/CapsLockX/commit/01feb10beb9004fc18e20e21f89b736b067a48bc))
- alt+tab modify volume ([0136195](https://github.com/snolab/CapsLockX/commit/0136195989fe2619d0bfcdd3c2bbb5c9ab95cca0))
- AltTab 时，按数字键让窗口在虚拟桌面间转移 ([27e3b2e](https://github.com/snolab/CapsLockX/commit/27e3b2eb06081d26c1f1f46e0327c5ad101de8cd))
- arrow speed up ([09ece0b](https://github.com/snolab/CapsLockX/commit/09ece0bdcddd52c20c0abb0fce3fbd06ffede89f))
- auto commit versioning ([ac60cb4](https://github.com/snolab/CapsLockX/commit/ac60cb4b0e4248b202eaed7a42d21b31efc76c8f))
- auto commit versioning ([861c901](https://github.com/snolab/CapsLockX/commit/861c901e1eeb1a8907b36609d40cd8a56a850a74))
- auto reload improved ([00da365](https://github.com/snolab/CapsLockX/commit/00da365abfff7638d28f46d162c54b043f3f706b))
- auto reload when config changed ([e8b1840](https://github.com/snolab/CapsLockX/commit/e8b184087832d625d15deeedc5daf7b1a1981f81))
- CapsLockX + Ctrl + Alt + r f | 垂直滚轮自动滚动（上 下） ([8b32921](https://github.com/snolab/CapsLockX/commit/8b32921a157310e1c2909e4adf7b39b43a860264))
- CapsLockX + h + t | 移位后删，大部分情况可代替退格键 ([a3f0358](https://github.com/snolab/CapsLockX/commit/a3f0358c8b78950fe1e8b0497cd303fbf26516be))
- CapsLockX\_更新记录 ([09f9e1d](https://github.com/snolab/CapsLockX/commit/09f9e1da27af95985848c35814debddf582cca39))
- CapsLockX 定时任务提高时间精度 ([c969651](https://github.com/snolab/CapsLockX/commit/c96965183fe12ac40c95a332256a18f76ba0b8c1))
- change icon url to CDN due to chocolatey requests ([5415a2a](https://github.com/snolab/CapsLockX/commit/5415a2afd9a21e04fe03170c4fe617ac9ab8a2c2))
- changelog ([99328b1](https://github.com/snolab/CapsLockX/commit/99328b120510ccb6a68f560e05977696b80078c0))
- choco-pack ([46f079a](https://github.com/snolab/CapsLockX/commit/46f079a1bef0665a8aa014201a95b7ac2122b4fd))
- config reload pass ([f6ea88c](https://github.com/snolab/CapsLockX/commit/f6ea88c10aea568632dafd9b171846ac33ef7310))
- config ui fix ([5a24293](https://github.com/snolab/CapsLockX/commit/5a24293c194b405c63f1296520e4091cccc3176f))
- date time input ([a53c4c5](https://github.com/snolab/CapsLockX/commit/a53c4c5fdb2ca01702a44104634cc8f6bdb2ec8f))
- delay shorten ([08b2add](https://github.com/snolab/CapsLockX/commit/08b2addae7a360a2b8b48a1dbde9f9bb9da5266d))
- delete unused modules ([73770bb](https://github.com/snolab/CapsLockX/commit/73770bbd99ae017fa88a3d28677adbc0631bf998))
- disable gitee and gitlab 仓库包 ([f5f4023](https://github.com/snolab/CapsLockX/commit/f5f402374d91f78b9adcf2ac47d9cbc9d694b32e))
- dont save user script ([f61702c](https://github.com/snolab/CapsLockX/commit/f61702c9419549b4df2b86e9bbe7604c630d9197))
- enhance switch to desktop by hotkey for win11 ([c7f47ae](https://github.com/snolab/CapsLockX/commit/c7f47aeff3ffbdd03267c3ed09ce53ecc035ea3d))
- first time notice in tomato life ([38903d8](https://github.com/snolab/CapsLockX/commit/38903d8c34377213fdaae2d0c842aa1110f5243c))
- fix config ahk path ([011fb71](https://github.com/snolab/CapsLockX/commit/011fb7194005770bbd836058d5a822610a1f9c98))
- fix config gui 更新配置修改界面 ([4678b3d](https://github.com/snolab/CapsLockX/commit/4678b3d669b796a132cbca398e9cb087566ecfd8))
- fix config lock 修复配置锁定 ([187939a](https://github.com/snolab/CapsLockX/commit/187939a9b0a3f30df3b7bdc529d8c999aff5303c))
- fix LICENCE.txt duplicate ([c58ac38](https://github.com/snolab/CapsLockX/commit/c58ac387316b649d61b73b71b154298bdb9ae35f))
- fix modules loader ([4355668](https://github.com/snolab/CapsLockX/commit/435566877ab5fc8d543c19df4e9ba3db66bec913))
- fix npx capslockx could not find capslockx-config.ahk ([b27c0d6](https://github.com/snolab/CapsLockX/commit/b27c0d617276b228d9bc2641a079abd29aaaa0ed))
- format ([a907ad0](https://github.com/snolab/CapsLockX/commit/a907ad0f6ad67c7b6f251d4243e832c3997e7f68))
- git add versioning files ([63f2ed7](https://github.com/snolab/CapsLockX/commit/63f2ed755a6b021f03a55963aec3e710884d1f8a))
- github aactions ([321e2a6](https://github.com/snolab/CapsLockX/commit/321e2a62bd508923cdab39ed0297c7cb8e9aad88))
- gitpush ([1897e09](https://github.com/snolab/CapsLockX/commit/1897e09ff67b2f9cb985ae7dbc2bac83ce105ea5))
- gitsync ([274fd57](https://github.com/snolab/CapsLockX/commit/274fd5748fe14743b8e0e55aa6dd6d364c79e7c9))
- hide updating msg ([cc22943](https://github.com/snolab/CapsLockX/commit/cc22943ea0a6c6e6dc6d9525a8d0debbddcae3f3))
- i18n ([127be0f](https://github.com/snolab/CapsLockX/commit/127be0fc1128ec8d2348241a5be6c684382a47a8))
- icon url ([d40fbd6](https://github.com/snolab/CapsLockX/commit/d40fbd61b143544fd99d55a69b95853fd5c7399d))
- ignore pacakge-lock ([b97028d](https://github.com/snolab/CapsLockX/commit/b97028d5ca1284f45e3eab1c54d47c0cf44bd6a5))
- ignore update conflit ([504c6be](https://github.com/snolab/CapsLockX/commit/504c6be02d8b1cee9b804f4b3b4d8ea1735acfd8))
- ignore user/ ([4209631](https://github.com/snolab/CapsLockX/commit/4209631151f78edc21331b5060afc0fa1c05f476))
- improve slower mouse with shift keys ([2bfb46a](https://github.com/snolab/CapsLockX/commit/2bfb46a529e9131e760e45e30499f7389dc6ac88))
- KeyWait 错误处理 ([29e5449](https://github.com/snolab/CapsLockX/commit/29e54495a9b9d951f35052a9ec6e564ca54c53a9))
- let lmb & rmb keywait forever ([655b695](https://github.com/snolab/CapsLockX/commit/655b695df9873ff4d2feed28c301d978764f0797))
- lights updateing ([6eb16c2](https://github.com/snolab/CapsLockX/commit/6eb16c2c926f8bbc6209bb7805c45a0fd441d4b7))
- lights updating ([52a12a0](https://github.com/snolab/CapsLockX/commit/52a12a03575a9194bf6143ef6240c281ae620aff))
- LKF 模块任务管理器热键兼容性修复 ([77607b9](https://github.com/snolab/CapsLockX/commit/77607b9b14ec9dbbb79876b538a7f95eff66b7a6))
- make sure startup ([e4d0125](https://github.com/snolab/CapsLockX/commit/e4d012561074e166ccb1faa2388521c22c7c8494))
- npm ignores for unacceptable content ([553ad94](https://github.com/snolab/CapsLockX/commit/553ad94979cb58542eca3b2e6d24547e6a38b899))
- OneNote 2016 外链功能排序增强 ([534cc45](https://github.com/snolab/CapsLockX/commit/534cc453e49b30d84592e2e3f7e73b655f841ab9))
- OneNote2016 按回车后 1 秒内，如果出现了安全警告窗口，则自动按 Yes ([f581142](https://github.com/snolab/CapsLockX/commit/f581142c16797c255e3671d494e7b970fa9efd18))
- OneNote2016_Win11_Detect ([79413be](https://github.com/snolab/CapsLockX/commit/79413be776be87ff0420895628ef599bb693698c))
- onenote2016 链接 expand 细节调整，帮助文件自动生成方法思考 ([fe11157](https://github.com/snolab/CapsLockX/commit/fe111578f39d0ddbca105311f50617c08937bd80))
- overwrite user module ([5795a3b](https://github.com/snolab/CapsLockX/commit/5795a3b26787289d0c1999d88be60623065fa52d))
- publish tool dir ([6ea169b](https://github.com/snolab/CapsLockX/commit/6ea169b760c3f7cfdf380ceb23d0c6e769d66c30))
- quick input ([4fc85fb](https://github.com/snolab/CapsLockX/commit/4fc85fb1df096d0a626054b69cf4bbbd06d2e9ad))
- regular fix ([a85a8f8](https://github.com/snolab/CapsLockX/commit/a85a8f88054a4a47a7cc473a4076b0a6dd744baa))
- reload ([065130b](https://github.com/snolab/CapsLockX/commit/065130b01a63cfc7ab75e4af809eb91a31b6b937))
- reload #IF ([4273755](https://github.com/snolab/CapsLockX/commit/42737551c937f33d8ff710c53e67f84aaa0f956a))
- remove ] & [:: LWin ([1e0cedf](https://github.com/snolab/CapsLockX/commit/1e0cedf9d677c51e2816896b52f5d2384f79aaba))
- remove core ahk exe ([9306c11](https://github.com/snolab/CapsLockX/commit/9306c110b7fcee9110032a5422f8d9bd704d2a8d))
- remove default task ([f0cb7ce](https://github.com/snolab/CapsLockX/commit/f0cb7ce4c1ef56eb1a68fb8812ef66a6079e298f))
- remove longpress to help ([a994731](https://github.com/snolab/CapsLockX/commit/a994731d595f49fd6f9ec8c021b8283c05f85795))
- rename npm run gitpush ([fa89220](https://github.com/snolab/CapsLockX/commit/fa89220c9d2cd39b1fbf5b17df852d3400521c08))
- show png format icons for chocolatey ([97e8711](https://github.com/snolab/CapsLockX/commit/97e871198005c5bb3a9ae5459a2f41096ef13a13))
- SwitchToDesktopByHotkey enhanced for win11 ([0e33d25](https://github.com/snolab/CapsLockX/commit/0e33d25db5258828f79e6cfcaf263af9999a263f))
- tasks bar jumping improve ([8088ed4](https://github.com/snolab/CapsLockX/commit/8088ed42945bd004a8e811c08ea246e3eba29af1))
- todo fix sendinput ([e96b4e8](https://github.com/snolab/CapsLockX/commit/e96b4e858982344a7394d22b617887ba0c73a52b))
- TransColor for iflywnd ([b26da9e](https://github.com/snolab/CapsLockX/commit/b26da9e0c3d5338adbd965657e165a48d7e8322e))
- tray version number ([495d217](https://github.com/snolab/CapsLockX/commit/495d2176b9937af957d80e63b48446b0907fadf3))
- update helps description 更新帮助模块描述 ([5fefadf](https://github.com/snolab/CapsLockX/commit/5fefadf2a7218f12aebec0f422a5f2094a801a41))
- update ignores ([5a65b45](https://github.com/snolab/CapsLockX/commit/5a65b45c4036df5df8f3c97788ed4531ef6c2042))
- update tomato life and fix reload ([cccfcc2](https://github.com/snolab/CapsLockX/commit/cccfcc27defcd64415f227443e18bb87469cbfd2))
- update 用 ConfigGet 防止触发自动重载 ([aaaa851](https://github.com/snolab/CapsLockX/commit/aaaa8517a938a0c007ebb1bea9df9ce5961e68b9))
- versioning ([94a4fe5](https://github.com/snolab/CapsLockX/commit/94a4fe5dbc00d4c64ce16faad603170d54dc5878))
- versioning ([83cce83](https://github.com/snolab/CapsLockX/commit/83cce8329ea48a9a64e306d736d2150177ed4f87))
- virtual desktop with win11 ([bffab64](https://github.com/snolab/CapsLockX/commit/bffab64aa8fa74811276dbbf49c43869b591d44c))
- virtual desktop with win11 ([fb7e0f7](https://github.com/snolab/CapsLockX/commit/fb7e0f76d8b0d22c9666d32b7db68202488760f6))
- win11 兼容增强与配置修复 ([df3df37](https://github.com/snolab/CapsLockX/commit/df3df3783b9bc38fdce2793c67bc77791e6d5cf2))
- working dir ([e4333ab](https://github.com/snolab/CapsLockX/commit/e4333abed42baa7f751ca02102753f67b40117ca))
- 交换删除键 ([e51ca0a](https://github.com/snolab/CapsLockX/commit/e51ca0a4606cb6f4e173b07ef866863b6561a6bf))
- 优化后置远程桌面窗口的逻辑 ([7832d67](https://github.com/snolab/CapsLockX/commit/7832d67273a2c0176605ed882513adbfb50e6538))
- 优化帮助界面 ([16cdab2](https://github.com/snolab/CapsLockX/commit/16cdab272c857ec4788a9345543146fb476db6d9))
- 优化快速窗口热键编辑流程和文件 qktqqktq ([c18f35b](https://github.com/snolab/CapsLockX/commit/c18f35bca1697a1cb8293e0f97507ceee6e66552))
- 优化滚动、清除标签 ([e83ec2a](https://github.com/snolab/CapsLockX/commit/e83ec2a0a7e54ffc6cd4108996c0245cc61ff109))
- 优化编辑增强选中行 ([53985d5](https://github.com/snolab/CapsLockX/commit/53985d56fb1a9fd89b0b2008814c99d2b3b247b5))
- 使普通的按方向窗口切换的热键与 CapsLockXMode 互不干扰 ([a2d6d7e](https://github.com/snolab/CapsLockX/commit/a2d6d7e0c21a85392796572cba7174b1d51bc792))
- 使用进程名 AHK ([d348514](https://github.com/snolab/CapsLockX/commit/d348514e57218d789c8e46e72b3d059f6b2edc9c))
- 修复 ignores 文件并加入 synergyd.exe ([a1c4676](https://github.com/snolab/CapsLockX/commit/a1c46763ac7f98e30d362d99a347785fef2176cc))
- 修复 T\_使用番茄报时 选项 ([d0c176c](https://github.com/snolab/CapsLockX/commit/d0c176c4faebc7a340ee685d0d895f2f89367fa0))
- 修复会清掉配置的 bug ([790d5b4](https://github.com/snolab/CapsLockX/commit/790d5b4450feae0616c970130e66b2924641bdf0))
- 修复定时任务时间间隔 ([a09030a](https://github.com/snolab/CapsLockX/commit/a09030ac62a57d0f15ea08f05eb7ccf83d94596e))
- 修复帮助文件加载时编码报错问题 ([e1f00c7](https://github.com/snolab/CapsLockX/commit/e1f00c751b75d91ba40162e4a1058038ac74c0bd))
- 修复根目录 readme 图片显示问题 ([523b861](https://github.com/snolab/CapsLockX/commit/523b861cd1f3a99456f48c27258a35156c99459c))
- 修复止动 bug ([3558950](https://github.com/snolab/CapsLockX/commit/35589503511fc197ec6b9a6586433072313bb137))
- 修复版本比较 ([0f31b8b](https://github.com/snolab/CapsLockX/commit/0f31b8b58a081e77e57f8820cab77c7fbbe2019e))
- 修复鼠标按键加 ctrl ([4a145b1](https://github.com/snolab/CapsLockX/commit/4a145b14418889b60fd8cc959b48b574b59861eb))
- 修改 CapsLockX\_更新提示 ([e366247](https://github.com/snolab/CapsLockX/commit/e366247b5a0b3b2edcc0e0a10180bef7e09ca6bd))
- 修改热键 CLX+B 为定位到任务栏、虚拟桌面整体迁移功能修复、普通用户权限重载代码优化 ([b27b24a](https://github.com/snolab/CapsLockX/commit/b27b24ab385d9aad245f15229f7493faab531be7))
- 删掉意外出现的配置文件 ([b51e79d](https://github.com/snolab/CapsLockX/commit/b51e79d3af1393ad906e949595b6d36ecc08b718))
- 删除转屏模块 ([e4793e7](https://github.com/snolab/CapsLockX/commit/e4793e77ebf3f316e1736c1c3a36cd71d214347e))
- 前删，后删逻辑优化 ([0c1a58b](https://github.com/snolab/CapsLockX/commit/0c1a58bad641fdec48f0786a0b7c7946448dd0de))
- 加一个换行 ([9f2bd7b](https://github.com/snolab/CapsLockX/commit/9f2bd7b7ebcf9ad2cdd0650b64454b5c65d29caa))
- 加入更新提示 ([1a25dc2](https://github.com/snolab/CapsLockX/commit/1a25dc2d4bcb8df3dfb47bc147fa041f3a6a3029))
- 加速模型优化 ([2a39820](https://github.com/snolab/CapsLockX/commit/2a398202de43bd209376aa87fdb8a7e9148acecb))
- 升级 git push 方式：合并 remote ([c8c40a8](https://github.com/snolab/CapsLockX/commit/c8c40a84071c63bd2f7f94da5852b3cc51db79a5))
- 双击 Ctrl+Alt+Shift 后置当前窗口时，自动激活任务栏。 ([8feea0d](https://github.com/snolab/CapsLockX/commit/8feea0d0a555dd0fea0e940f79ac973098b6bbbf))
- 取消讯飞半透明 ([c78ad40](https://github.com/snolab/CapsLockX/commit/c78ad40230b28361c8302feded30f6f12c157c33))
- 后置当前窗口，用于远程桌面与虚拟机，使其可与本机桌面窗口同时显示 ([ca74fd9](https://github.com/snolab/CapsLockX/commit/ca74fd9dd0e9e90e66353413b0efaabc632d3eef))
- 启用 docsify ([7c81c0b](https://github.com/snolab/CapsLockX/commit/7c81c0b172afdff8d74496bbca9e7e9070f17cb8))
- 在 OneNote 笔记内部直接 SendEvent 上下方向键无反应， 故使用 ControlSend ([6b1db7e](https://github.com/snolab/CapsLockX/commit/6b1db7e38547c7409486ed3c22156ac430ec6989))
- 增加右手 Win 键模拟 ([ca1adb6](https://github.com/snolab/CapsLockX/commit/ca1adb6f8ca0fae9cdf65813101065ec05721781))
- 完善配置锁 ([654d201](https://github.com/snolab/CapsLockX/commit/654d201a1469f35c5eb279e0fc78c39e499658a8))
- 定时任务默认禁用 [有一个难以复现的 bug・Issue [#17](https://github.com/snolab/CapsLockX/issues/17)・snolab/CapsLockX](https://github.com/snolab/CapsLockX/issues/17) ([181dd03](https://github.com/snolab/CapsLockX/commit/181dd03a6afccdb8765ed2eec3506df4c961dc95))
- 尝试修复滚轮不停问题 ([2b066ed](https://github.com/snolab/CapsLockX/commit/2b066edaffb827eaa4e4d56d08c1934a2e0f6427))
- 尝试重置滚动不停问题 ([5b69426](https://github.com/snolab/CapsLockX/commit/5b6942663cbf70379638b74f4db194945396e630))
- 帮助生成格式化尝试 ([2cefccb](https://github.com/snolab/CapsLockX/commit/2cefccb8156a7e1a6a8bab05639705504399c87a))
- 平移导航 旋转导航 ([52c90db](https://github.com/snolab/CapsLockX/commit/52c90db28c8da9eca2ffd20083432a3a984b191e))
- 开机运行模块提取 ([163809f](https://github.com/snolab/CapsLockX/commit/163809fc7705c01993a27df7a5231aa51942e652))
- 异常退出处理 ([9fef53d](https://github.com/snolab/CapsLockX/commit/9fef53ddb0e9421cb718e86ae9a583f991b9b669))
- 快捷输入文档更新、随机数各类增加 ([c1ea9c9](https://github.com/snolab/CapsLockX/commit/c1ea9c99ea34c168b015a8424f00aa0b6446ca61))
- 快速窗口热键编辑用户模块路径 ([c1ebc5c](https://github.com/snolab/CapsLockX/commit/c1ebc5c957a91eea7c11f115d3c95e8987188651))
- 把远程桌面增强合并到窗口增强模块 ([d92df0a](https://github.com/snolab/CapsLockX/commit/d92df0a3801cf9166f274a3ac97875a8d99822dc))
- 按住其它键的时候 不触发 CapsLockX 避免影响打字 ([3daab90](https://github.com/snolab/CapsLockX/commit/3daab90391aa1e66b9f929f508d7f9844d2495bb))
- 提供 EvalJS 端口配置选项 ([cdacfbb](https://github.com/snolab/CapsLockX/commit/cdacfbbe0b6dc3007ae41ab911f8ab2b1c6a0ff9))
- 改进帮助界面 ([6ac26e7](https://github.com/snolab/CapsLockX/commit/6ac26e7a623953c2aba37243a9575372600fd249))
- 时间戳指令标准化 ([3cdfedc](https://github.com/snolab/CapsLockX/commit/3cdfedc3973ac601e1d5c1110651c89a41eded1f))
- 暂时隐藏更新提示 ([c27649b](https://github.com/snolab/CapsLockX/commit/c27649b0673ab955664bf6e22c99c80f02c7e068))
- 更新包脚本（暂存） ([a4a7ef9](https://github.com/snolab/CapsLockX/commit/a4a7ef9271e01d20b20ec3c4674ac6e0751fbe23))
- 更新屏幕旋转组件，增加兼容性 ([d9c9e55](https://github.com/snolab/CapsLockX/commit/d9c9e55d49296aba3a6cd7d8db5c8b6a7afbf96b))
- 桌面 QQ 增强 更换条件函数 ([f5b7983](https://github.com/snolab/CapsLockX/commit/f5b7983b47b28fd5b5dc049b7ce4a652caa1b265))
- 模块加载 robust 增强 ([fa8d84d](https://github.com/snolab/CapsLockX/commit/fa8d84d7df1254c160ab269af656d92d66c2d0da))
- 模拟中键将暂停滚动 ([3e1fe75](https://github.com/snolab/CapsLockX/commit/3e1fe75294d29bedd3baf2fda778e8a133e8b23e))
- 模拟鼠标加入强动标记 ([06fb362](https://github.com/snolab/CapsLockX/commit/06fb362f91ee82a6a7fe6d6704670cf43d1233de))
- 止动函数提前 ([b54a54e](https://github.com/snolab/CapsLockX/commit/b54a54ebc07e2bf4b3d7fe9867a890e7ac74eb41))
- 添加 github publish 工作流 ([10b4e22](https://github.com/snolab/CapsLockX/commit/10b4e22f707db41ab980d67aca15d7b2320729f2))
- 添加脚本描述 ([8bad5b1](https://github.com/snolab/CapsLockX/commit/8bad5b11221c0a00f65062d2953d75f22b81f871))
- 清理旧代码、分离开发工具目录、修复第一次重载失效的问题、清理发布包中的开发文件 ([244d08a](https://github.com/snolab/CapsLockX/commit/244d08ac2fb71e7e306f52101bb96b7cff079a39))
- 清除不必要的 keywait ([b9b8975](https://github.com/snolab/CapsLockX/commit/b9b89753424e29f012f178deb8d7ec5bf42d4984))
- 滚动模拟鲁棒性增强、调整滚动热键冲突、简化中键触发逻辑 ([29a72bb](https://github.com/snolab/CapsLockX/commit/29a72bba5a13d1566e419893c35ac0fd05a17e61))
- 用 ConfigGet 防止触发自动重载 ([1b0585e](https://github.com/snolab/CapsLockX/commit/1b0585ef023fff8e9598ce470f03458298802255))
- 番茄报时配置修复 ([542e3af](https://github.com/snolab/CapsLockX/commit/542e3af23740b354b8e2c02ae73b8c1480e345c7))
- 番茄时钟正名 ([3fbee99](https://github.com/snolab/CapsLockX/commit/3fbee99abff4a2cddcaf11b68d9599c64ffb0535))
- 移除无更新提示 ([9cbbc27](https://github.com/snolab/CapsLockX/commit/9cbbc273eff19e84acb0076d720cf5325c2a633d))
- 空格键长按还原输出空格功能 ([91cef7f](https://github.com/snolab/CapsLockX/commit/91cef7f4c0a3ce79422164b84b988f4dde635ba0))
- 窗口切换优化 ([f2d90c9](https://github.com/snolab/CapsLockX/commit/f2d90c9f778243222f7f5c70c63a7a3ef9330770))
- 窗口排序优化，同名进程放一起 ([7c6afcf](https://github.com/snolab/CapsLockX/commit/7c6afcf500cdb5d77f97d0c6e350981ff2af0bc6))
- 自动更新完善 ([04f6f69](https://github.com/snolab/CapsLockX/commit/04f6f6982a743b1ab4a1c37b7ecac36c09e48f19))
- 自动更新防多开 ([a14e339](https://github.com/snolab/CapsLockX/commit/a14e3391288bd7103478a6f760bbe5dc9dbd75b8))
- 观察到 r up 和 f Up 偶尔其中一个会随机失效，原因不明，尝试修复 ([d092f5e](https://github.com/snolab/CapsLockX/commit/d092f5e3301174fd8f70e4795f2836a4993c87ed))
- 解决配置文件编码问题 ([90af027](https://github.com/snolab/CapsLockX/commit/90af027751f53e388f0c106c68ba0aa3cebc1c56))
- 解决配置文件编码问题，使用 UTF-16 编码编写 ini ([fe3bf32](https://github.com/snolab/CapsLockX/commit/fe3bf326e75b9c915242e256ab292107ba3683c5))
- 讯飞语音输入法切换路径读取和窗口点击切换修复 ([759748e](https://github.com/snolab/CapsLockX/commit/759748eb7d016867f2e53ef90c1d2ad42569f15a))
- 调整鼠标模拟速度默认配置 ([26b8cf4](https://github.com/snolab/CapsLockX/commit/26b8cf42957e8864755801de0676a7c6e92ed643))
- 退出 CLX 模式/进入 CLX 模式 的悬浮小提示自动消失 ([2f40c35](https://github.com/snolab/CapsLockX/commit/2f40c3557cc20ca61b67b9f2ea13f17dc16b612a))
- 配置刷新 ([83f578e](https://github.com/snolab/CapsLockX/commit/83f578e4d8322ab81213e55979ea19919bea3fce))
- 配置文件编码清洗优化 ([71c79d1](https://github.com/snolab/CapsLockX/commit/71c79d1ba25962572bb0b2bb526a91c757d006ef))
- 配置文件编辑 CapsLockXMode ([e8b2a82](https://github.com/snolab/CapsLockX/commit/e8b2a823c126cfbab87b1d6e496703fb110bd0fe))
- 配置项优化 ([91ee1df](https://github.com/snolab/CapsLockX/commit/91ee1dfc83f882de3699c0f5a1eba53348e96cc6))
- 重载权限优化 ([40107c1](https://github.com/snolab/CapsLockX/commit/40107c1b592bab4a0ce77277ca30620d8a4035ea))
- 锁屏息屏优化 ([5fc30d9](https://github.com/snolab/CapsLockX/commit/5fc30d9bbed25aed573eda2154a419643a961b94))
- 附件增加 .nupkg ([628f808](https://github.com/snolab/CapsLockX/commit/628f8080551c2f06a16097c6279f6ea38bb88df0))
- **雪星并击:** 代码格式修复 ([73326d3](https://github.com/snolab/CapsLockX/commit/73326d3062207c5db77e0664db35c2c90cabcb8c))
- 鼠标模拟速度调整 ([76e06fd](https://github.com/snolab/CapsLockX/commit/76e06fd7dc003b790c364a4586143ace35c6ea18))
- 鼠标速度调整 ([a1e1201](https://github.com/snolab/CapsLockX/commit/a1e1201e51001f32b583b897c5235747e4597e3c))

## [1.22.0](https://github.com/snolab/CapsLockX/compare/v1.21.21...v1.22.0) (2022-02-17)

### Features

- 增加模块禁用配置功能于配置文件[ModuleDisable]分区 ([68a0d5c](https://github.com/snolab/CapsLockX/commit/68a0d5c08facefaaf2613980464f5a0335addce3)), closes [#27](https://github.com/snolab/CapsLockX/issues/27)

### Bug Fixes

- fix config gui 更新配置修改界面 ([4678b3d](https://github.com/snolab/CapsLockX/commit/4678b3d669b796a132cbca398e9cb087566ecfd8))
- fix config lock 修复配置锁定 ([187939a](https://github.com/snolab/CapsLockX/commit/187939a9b0a3f30df3b7bdc529d8c999aff5303c))
- update helps description 更新帮助模块描述 ([5fefadf](https://github.com/snolab/CapsLockX/commit/5fefadf2a7218f12aebec0f422a5f2094a801a41))
- 快捷输入文档更新、随机数各类增加 ([c1ea9c9](https://github.com/snolab/CapsLockX/commit/c1ea9c99ea34c168b015a8424f00aa0b6446ca61))
- 桌面 QQ 增强 更换条件函数 ([f5b7983](https://github.com/snolab/CapsLockX/commit/f5b7983b47b28fd5b5dc049b7ce4a652caa1b265))
- 添加脚本描述 ([8bad5b1](https://github.com/snolab/CapsLockX/commit/8bad5b11221c0a00f65062d2953d75f22b81f871))
- **雪星并击:** 代码格式修复 ([73326d3](https://github.com/snolab/CapsLockX/commit/73326d3062207c5db77e0664db35c2c90cabcb8c))

### [1.21.21](https://github.com/snolab/CapsLockX/compare/v1.21.20...v1.21.21) (2022-01-21)

### [1.21.20](https://github.com/snolab/CapsLockX/compare/v1.21.19...v1.21.20) (2022-01-20)

### [1.21.19](https://github.com/snolab/CapsLockX/compare/v1.21.17...v1.21.19) (2022-01-20)

### [1.21.18](https://github.com/snolab/CapsLockX/compare/v1.21.17...v1.21.18) (2022-01-20)

### [1.21.17](https://github.com/snolab/CapsLockX/compare/v1.21.15...v1.21.17) (2022-01-20)

### [1.21.16](https://github.com/snolab/CapsLockX/compare/v1.21.15...v1.21.16) (2022-01-20)

### [1.21.15](https://github.com/snolab/CapsLockX/compare/v1.21.14...v1.21.15) (2022-01-20)

### Bug Fixes

- 附件增加 .nupkg ([628f808](https://github.com/snolab/CapsLockX/commit/628f8080551c2f06a16097c6279f6ea38bb88df0))

### [1.21.14](https://github.com/snolab/CapsLockX/compare/v1.21.13...v1.21.14) (2022-01-20)

### Bug Fixes

- git add versioning files ([63f2ed7](https://github.com/snolab/CapsLockX/commit/63f2ed755a6b021f03a55963aec3e710884d1f8a))

### [1.21.13](https://github.com/snolab/CapsLockX/compare/v1.21.12...v1.21.13) (2022-01-20)

### Bug Fixes

- versioning ([94a4fe5](https://github.com/snolab/CapsLockX/commit/94a4fe5dbc00d4c64ce16faad603170d54dc5878))

### [1.21.12](https://github.com/snolab/CapsLockX/compare/v1.21.11...v1.21.12) (2022-01-20)

### [1.21.11](https://github.com/snolab/CapsLockX/compare/v1.21.10...v1.21.11) (2022-01-20)

### [1.21.10](https://github.com/snolab/CapsLockX/compare/v1.21.9...v1.21.10) (2022-01-20)

### [1.21.9](https://github.com/snolab/CapsLockX/compare/v1.21.8...v1.21.9) (2022-01-20)

### [1.21.8](https://github.com/snolab/CapsLockX/compare/v1.21.7...v1.21.8) (2022-01-20)

### [1.21.7](https://github.com/snolab/CapsLockX/compare/v1.21.6...v1.21.7) (2022-01-20)

### [1.21.6](https://github.com/snolab/CapsLockX/compare/v1.21.5...v1.21.6) (2022-01-20)

### Bug Fixes

- ignore pacakge-lock ([b97028d](https://github.com/snolab/CapsLockX/commit/b97028d5ca1284f45e3eab1c54d47c0cf44bd6a5))
- todo fix sendinput ([e96b4e8](https://github.com/snolab/CapsLockX/commit/e96b4e858982344a7394d22b617887ba0c73a52b))
- virtual desktop with win11 ([bffab64](https://github.com/snolab/CapsLockX/commit/bffab64aa8fa74811276dbbf49c43869b591d44c))
- virtual desktop with win11 ([fb7e0f7](https://github.com/snolab/CapsLockX/commit/fb7e0f76d8b0d22c9666d32b7db68202488760f6))

## [1.21.5](https://github.com/snolab/CapsLockX/compare/v1.21.4...v1.21.5) (2022-01-11)

### Bug Fixes

- choco-pack ([46f079a](https://github.com/snolab/CapsLockX/commit/46f079a1bef0665a8aa014201a95b7ac2122b4fd))

## [1.21.4](https://github.com/snolab/CapsLockX/compare/v1.21.3...v1.21.4) (2022-01-10)

### Bug Fixes

- arrow speed up ([09ece0b](https://github.com/snolab/CapsLockX/commit/09ece0bdcddd52c20c0abb0fce3fbd06ffede89f))
- enhance switch to desktop by hotkey for win11 ([c7f47ae](https://github.com/snolab/CapsLockX/commit/c7f47aeff3ffbdd03267c3ed09ce53ecc035ea3d))
- format ([a907ad0](https://github.com/snolab/CapsLockX/commit/a907ad0f6ad67c7b6f251d4243e832c3997e7f68))
- OneNote2016_Win11_Detect ([79413be](https://github.com/snolab/CapsLockX/commit/79413be776be87ff0420895628ef599bb693698c))
- SwitchToDesktopByHotkey enhanced for win11 ([0e33d25](https://github.com/snolab/CapsLockX/commit/0e33d25db5258828f79e6cfcaf263af9999a263f))

## [1.21.3](https://github.com/snolab/CapsLockX/compare/v1.21.2...v1.21.3) (2022-01-06)

### Bug Fixes

- add version name ([01feb10](https://github.com/snolab/CapsLockX/commit/01feb10beb9004fc18e20e21f89b736b067a48bc))
- CapsLockX\_更新记录 ([09f9e1d](https://github.com/snolab/CapsLockX/commit/09f9e1da27af95985848c35814debddf582cca39))
- config reload pass ([f6ea88c](https://github.com/snolab/CapsLockX/commit/f6ea88c10aea568632dafd9b171846ac33ef7310))
- config ui fix ([5a24293](https://github.com/snolab/CapsLockX/commit/5a24293c194b405c63f1296520e4091cccc3176f))
- delay shorten ([08b2add](https://github.com/snolab/CapsLockX/commit/08b2addae7a360a2b8b48a1dbde9f9bb9da5266d))
- dont save user script ([f61702c](https://github.com/snolab/CapsLockX/commit/f61702c9419549b4df2b86e9bbe7604c630d9197))
- fix config ahk path ([011fb71](https://github.com/snolab/CapsLockX/commit/011fb7194005770bbd836058d5a822610a1f9c98))
- fix modules loader ([4355668](https://github.com/snolab/CapsLockX/commit/435566877ab5fc8d543c19df4e9ba3db66bec913))
- fix npx capslockx could not find capslockx-config.ahk ([b27c0d6](https://github.com/snolab/CapsLockX/commit/b27c0d617276b228d9bc2641a079abd29aaaa0ed))
- github aactions ([321e2a6](https://github.com/snolab/CapsLockX/commit/321e2a62bd508923cdab39ed0297c7cb8e9aad88))
- hide updating msg ([cc22943](https://github.com/snolab/CapsLockX/commit/cc22943ea0a6c6e6dc6d9525a8d0debbddcae3f3))
- improve slower mouse with shift keys ([2bfb46a](https://github.com/snolab/CapsLockX/commit/2bfb46a529e9131e760e45e30499f7389dc6ac88))
- lights updateing ([6eb16c2](https://github.com/snolab/CapsLockX/commit/6eb16c2c926f8bbc6209bb7805c45a0fd441d4b7))
- lights updating ([52a12a0](https://github.com/snolab/CapsLockX/commit/52a12a03575a9194bf6143ef6240c281ae620aff))
- LKF 模块任务管理器热键兼容性修复 ([77607b9](https://github.com/snolab/CapsLockX/commit/77607b9b14ec9dbbb79876b538a7f95eff66b7a6))
- make sure startup ([e4d0125](https://github.com/snolab/CapsLockX/commit/e4d012561074e166ccb1faa2388521c22c7c8494))
- quick input ([4fc85fb](https://github.com/snolab/CapsLockX/commit/4fc85fb1df096d0a626054b69cf4bbbd06d2e9ad))
- win11 兼容增强与配置修复 ([df3df37](https://github.com/snolab/CapsLockX/commit/df3df3783b9bc38fdce2793c67bc77791e6d5cf2))
- 增加右手 Win 键模拟 ([ca1adb6](https://github.com/snolab/CapsLockX/commit/ca1adb6f8ca0fae9cdf65813101065ec05721781))
- 平移导航 旋转导航 ([52c90db](https://github.com/snolab/CapsLockX/commit/52c90db28c8da9eca2ffd20083432a3a984b191e))
- 番茄时钟正名 ([3fbee99](https://github.com/snolab/CapsLockX/commit/3fbee99abff4a2cddcaf11b68d9599c64ffb0535))
- 窗口切换优化 ([f2d90c9](https://github.com/snolab/CapsLockX/commit/f2d90c9f778243222f7f5c70c63a7a3ef9330770))
- 窗口排序优化，同名进程放一起 ([7c6afcf](https://github.com/snolab/CapsLockX/commit/7c6afcf500cdb5d77f97d0c6e350981ff2af0bc6))
- 鼠标模拟速度调整 ([76e06fd](https://github.com/snolab/CapsLockX/commit/76e06fd7dc003b790c364a4586143ace35c6ea18))
- 鼠标速度调整 ([a1e1201](https://github.com/snolab/CapsLockX/commit/a1e1201e51001f32b583b897c5235747e4597e3c))

### Features

- QuickTips ([f5985c7](https://github.com/snolab/CapsLockX/commit/f5985c7d62724ea100c2f1f55d83253cb62f2199))

## [1.21.2](https://github.com/snolab/CapsLockX/compare/v1.21.1...v1.21.2) (2021-11-24)

### Bug Fixes

- fix LICENCE.txt duplicate ([c58ac38](https://github.com/snolab/CapsLockX/commit/c58ac387316b649d61b73b71b154298bdb9ae35f))
- 暂时隐藏更新提示 ([c27649b](https://github.com/snolab/CapsLockX/commit/c27649b0673ab955664bf6e22c99c80f02c7e068))
- 配置刷新 ([83f578e](https://github.com/snolab/CapsLockX/commit/83f578e4d8322ab81213e55979ea19919bea3fce))
- 配置项优化 ([91ee1df](https://github.com/snolab/CapsLockX/commit/91ee1dfc83f882de3699c0f5a1eba53348e96cc6))

## [1.21.1](https://github.com/snolab/CapsLockX/compare/v1.21.0...v1.21.1) (2021-10-31)

### Bug Fixes

- 优化编辑增强选中行 ([53985d5](https://github.com/snolab/CapsLockX/commit/53985d56fb1a9fd89b0b2008814c99d2b3b247b5))
- 加速模型优化 ([2a39820](https://github.com/snolab/CapsLockX/commit/2a398202de43bd209376aa87fdb8a7e9148acecb))
- 止动函数提前 ([b54a54e](https://github.com/snolab/CapsLockX/commit/b54a54ebc07e2bf4b3d7fe9867a890e7ac74eb41))

# [1.21.0](https://github.com/snolab/CapsLockX/compare/v1.20.2...v1.21.0) (2021-10-18)

### Features

- BlenderEnhanced ([345a9b6](https://github.com/snolab/CapsLockX/commit/345a9b694806a5ce8815651642a6e55cc9d84bb7))

## [1.20.2](https://github.com/snolab/CapsLockX/compare/v1.20.1...v1.20.2) (2021-10-15)

### Bug Fixes

- onenote2016 链接 expand 细节调整，帮助文件自动生成方法思考 ([fe11157](https://github.com/snolab/CapsLockX/commit/fe111578f39d0ddbca105311f50617c08937bd80))
- 帮助生成格式化尝试 ([2cefccb](https://github.com/snolab/CapsLockX/commit/2cefccb8156a7e1a6a8bab05639705504399c87a))

## [1.20.1](https://github.com/snolab/CapsLockX/compare/v1.20.0...v1.20.1) (2021-09-14)

### Bug Fixes

- 修复止动 bug ([3558950](https://github.com/snolab/CapsLockX/commit/35589503511fc197ec6b9a6586433072313bb137))

# [1.20.0](https://github.com/snolab/CapsLockX/compare/v1.19.7...v1.20.0) (2021-09-12)

### Bug Fixes

- auto reload improved ([00da365](https://github.com/snolab/CapsLockX/commit/00da365abfff7638d28f46d162c54b043f3f706b))

### Features

- 重写时基加速模型，优化流畅度和运动帧数，实现变频稳定算法 ([3baecc9](https://github.com/snolab/CapsLockX/commit/3baecc91760e8700f0400b7f374663d77e306668))

## [1.19.7](https://github.com/snolab/CapsLockX/compare/v1.19.6...v1.19.7) (2021-09-11)

### Bug Fixes

- icon url ([d40fbd6](https://github.com/snolab/CapsLockX/commit/d40fbd61b143544fd99d55a69b95853fd5c7399d))

## [1.19.6](https://github.com/snolab/CapsLockX/compare/v1.19.5...v1.19.6) (2021-09-11)

### Bug Fixes

- change icon url to CDN due to chocolatey requests ([5415a2a](https://github.com/snolab/CapsLockX/commit/5415a2afd9a21e04fe03170c4fe617ac9ab8a2c2))
- show png format icons for chocolatey ([97e8711](https://github.com/snolab/CapsLockX/commit/97e871198005c5bb3a9ae5459a2f41096ef13a13))

## [1.19.5](https://github.com/snolab/CapsLockX/compare/v1.19.4...v1.19.5) (2021-09-02)

### Bug Fixes

- 取消讯飞半透明 ([c78ad40](https://github.com/snolab/CapsLockX/commit/c78ad40230b28361c8302feded30f6f12c157c33))

## [1.19.4](https://github.com/snolab/CapsLockX/compare/v1.19.3...v1.19.4) (2021-08-26)

## [1.19.3](https://github.com/snolab/CapsLockX/compare/v1.19.2...v1.19.3) (2021-08-26)

### Bug Fixes

- CapsLockX + Ctrl + Alt + r f | 垂直滚轮自动滚动（上 下） ([8b32921](https://github.com/snolab/CapsLockX/commit/8b32921a157310e1c2909e4adf7b39b43a860264))
- CapsLockX + h + t | 移位后删，大部分情况可代替退格键 ([a3f0358](https://github.com/snolab/CapsLockX/commit/a3f0358c8b78950fe1e8b0497cd303fbf26516be))

## [1.19.2](https://github.com/snolab/CapsLockX/compare/v1.19.1...v1.19.2) (2021-08-21)

### Bug Fixes

- reload ([065130b](https://github.com/snolab/CapsLockX/commit/065130b01a63cfc7ab75e4af809eb91a31b6b937))
- remove longpress to help ([a994731](https://github.com/snolab/CapsLockX/commit/a994731d595f49fd6f9ec8c021b8283c05f85795))
- 退出 CLX 模式/进入 CLX 模式 的悬浮小提示自动消失 ([2f40c35](https://github.com/snolab/CapsLockX/commit/2f40c3557cc20ca61b67b9f2ea13f17dc16b612a))

## [1.19.1](https://github.com/snolab/CapsLockX/compare/v1.19.0...v1.19.1) (2021-08-17)

# [1.19.0](https://github.com/snolab/CapsLockX/compare/v1.18.11...v1.19.0) (2021-08-17)

### Bug Fixes

- alt+tab modify volume ([0136195](https://github.com/snolab/CapsLockX/commit/0136195989fe2619d0bfcdd3c2bbb5c9ab95cca0))

### Features

- long-press to lock in CLX mode ([e9884da](https://github.com/snolab/CapsLockX/commit/e9884dadb33a86c69f0e9756eb45c6c2b0af3c9e))

## [1.18.11](https://github.com/snolab/CapsLockX/compare/v1.18.10...v1.18.11) (2021-08-01)

### Bug Fixes

- TransColor for iflywnd ([b26da9e](https://github.com/snolab/CapsLockX/commit/b26da9e0c3d5338adbd965657e165a48d7e8322e))

## [1.18.10](https://github.com/snolab/CapsLockX/compare/v1.18.9...v1.18.10) (2021-07-26)

### Bug Fixes

- first time notice in tomato life ([38903d8](https://github.com/snolab/CapsLockX/commit/38903d8c34377213fdaae2d0c842aa1110f5243c))

## [1.18.9](https://github.com/snolab/CapsLockX/compare/v1.18.8...v1.18.9) (2021-07-26)

### Bug Fixes

- tasks bar jumping improve ([8088ed4](https://github.com/snolab/CapsLockX/commit/8088ed42945bd004a8e811c08ea246e3eba29af1))
- update tomato life and fix reload ([cccfcc2](https://github.com/snolab/CapsLockX/commit/cccfcc27defcd64415f227443e18bb87469cbfd2))

## [1.18.8](https://github.com/snolab/CapsLockX/compare/v1.18.7...v1.18.8) (2021-06-16)

## [1.18.7](https://github.com/snolab/CapsLockX/compare/v1.18.6...v1.18.7) (2021-06-09)

### Bug Fixes

- regular fix ([a85a8f8](https://github.com/snolab/CapsLockX/commit/a85a8f88054a4a47a7cc473a4076b0a6dd744baa))

## [1.18.6](https://github.com/snolab/CapsLockX/compare/v1.18.5...v1.18.6) (2021-05-08)

### Bug Fixes

- 交换删除键 ([e51ca0a](https://github.com/snolab/CapsLockX/commit/e51ca0a4606cb6f4e173b07ef866863b6561a6bf))
- 加入更新提示 ([1a25dc2](https://github.com/snolab/CapsLockX/commit/1a25dc2d4bcb8df3dfb47bc147fa041f3a6a3029))

## [1.18.5](https://github.com/snolab/CapsLockX/compare/v1.18.4...v1.18.5) (2021-05-08)

### Bug Fixes

- remove core ahk exe ([9306c11](https://github.com/snolab/CapsLockX/commit/9306c110b7fcee9110032a5422f8d9bd704d2a8d))

## [1.18.4](https://github.com/snolab/CapsLockX/compare/v1.18.3...v1.18.4) (2021-05-08)

## [1.18.3](https://github.com/snolab/CapsLockX/compare/v1.18.2...v1.18.3) (2021-05-08)

### Bug Fixes

- reload #IF ([4273755](https://github.com/snolab/CapsLockX/commit/42737551c937f33d8ff710c53e67f84aaa0f956a))
- 修改热键 CLX+B 为定位到任务栏、虚拟桌面整体迁移功能修复、普通用户权限重载代码优化 ([b27b24a](https://github.com/snolab/CapsLockX/commit/b27b24ab385d9aad245f15229f7493faab531be7))

## [1.18.2](https://github.com/snolab/CapsLockX/compare/v1.18.1...v1.18.2) (2021-05-07)

### Bug Fixes

- 修复 ignores 文件并加入 synergyd.exe ([a1c4676](https://github.com/snolab/CapsLockX/commit/a1c46763ac7f98e30d362d99a347785fef2176cc))

## [1.18.1](https://github.com/snolab/CapsLockX/compare/v1.18.0...v1.18.1) (2021-05-04)

# [1.18.0](https://github.com/snolab/CapsLockX/compare/v1.17.2...v1.18.0) (2021-05-03)

### Bug Fixes

- AltTab 时，按数字键让窗口在虚拟桌面间转移 ([27e3b2e](https://github.com/snolab/CapsLockX/commit/27e3b2eb06081d26c1f1f46e0327c5ad101de8cd))
- 使普通的按方向窗口切换的热键与 CapsLockXMode 互不干扰 ([a2d6d7e](https://github.com/snolab/CapsLockX/commit/a2d6d7e0c21a85392796572cba7174b1d51bc792))
- 删除转屏模块 ([e4793e7](https://github.com/snolab/CapsLockX/commit/e4793e77ebf3f316e1736c1c3a36cd71d214347e))

### Features

- Win + Shift + hjkl | 在窗口之间按方向切换焦点 | ([4d7d6c0](https://github.com/snolab/CapsLockX/commit/4d7d6c067608322898a384fb7b7a87741f049bfb))

## [1.17.2](https://github.com/snolab/CapsLockX/compare/v1.17.1...v1.17.2) (2021-04-28)

### Bug Fixes

- ignore update conflit ([504c6be](https://github.com/snolab/CapsLockX/commit/504c6be02d8b1cee9b804f4b3b4d8ea1735acfd8))
- 修复帮助文件加载时编码报错问题 ([e1f00c7](https://github.com/snolab/CapsLockX/commit/e1f00c751b75d91ba40162e4a1058038ac74c0bd))

## [1.17.1](https://github.com/snolab/CapsLockX/compare/v1.17.0...v1.17.1) (2021-04-26)

### Bug Fixes

- let lmb & rmb keywait forever ([655b695](https://github.com/snolab/CapsLockX/commit/655b695df9873ff4d2feed28c301d978764f0797))
- 尝试修复滚轮不停问题 ([2b066ed](https://github.com/snolab/CapsLockX/commit/2b066edaffb827eaa4e4d56d08c1934a2e0f6427))

# [1.17.0](https://github.com/snolab/CapsLockX/compare/v1.16.6...v1.17.0) (2021-04-26)

### Bug Fixes

- 尝试重置滚动不停问题 ([5b69426](https://github.com/snolab/CapsLockX/commit/5b6942663cbf70379638b74f4db194945396e630))
- 清除不必要的 keywait ([b9b8975](https://github.com/snolab/CapsLockX/commit/b9b89753424e29f012f178deb8d7ec5bf42d4984))

### Features

- 在托盘图标或任务栏任务上，选择退出按钮 ([4e4da34](https://github.com/snolab/CapsLockX/commit/4e4da34da7996880d82a5258c06fb5eda8eb5e17))

## [1.16.6](https://github.com/snolab/CapsLockX/compare/v1.16.5...v1.16.6) (2021-04-22)

### Bug Fixes

- 清理旧代码、分离开发工具目录、修复第一次重载失效的问题、清理发布包中的开发文件 ([244d08a](https://github.com/snolab/CapsLockX/commit/244d08ac2fb71e7e306f52101bb96b7cff079a39))

## [1.16.5](https://github.com/snolab/CapsLockX/compare/v1.16.4...v1.16.5) (2021-04-21)

### Bug Fixes

- i18n ([127be0f](https://github.com/snolab/CapsLockX/commit/127be0fc1128ec8d2348241a5be6c684382a47a8))
- 把远程桌面增强合并到窗口增强模块 ([d92df0a](https://github.com/snolab/CapsLockX/commit/d92df0a3801cf9166f274a3ac97875a8d99822dc))
- 提供 EvalJS 端口配置选项 ([cdacfbb](https://github.com/snolab/CapsLockX/commit/cdacfbbe0b6dc3007ae41ab911f8ab2b1c6a0ff9))
- 改进帮助界面 ([6ac26e7](https://github.com/snolab/CapsLockX/commit/6ac26e7a623953c2aba37243a9575372600fd249))

## [1.16.4](https://github.com/snolab/CapsLockX/compare/v1.16.3...v1.16.4) (2021-04-18)

### Bug Fixes

- date time input ([a53c4c5](https://github.com/snolab/CapsLockX/commit/a53c4c5fdb2ca01702a44104634cc8f6bdb2ec8f))
- delete unused modules ([73770bb](https://github.com/snolab/CapsLockX/commit/73770bbd99ae017fa88a3d28677adbc0631bf998))
- overwrite user module ([5795a3b](https://github.com/snolab/CapsLockX/commit/5795a3b26787289d0c1999d88be60623065fa52d))
- update 用 ConfigGet 防止触发自动重载 ([aaaa851](https://github.com/snolab/CapsLockX/commit/aaaa8517a938a0c007ebb1bea9df9ce5961e68b9))
- 前删，后删逻辑优化 ([0c1a58b](https://github.com/snolab/CapsLockX/commit/0c1a58bad641fdec48f0786a0b7c7946448dd0de))
- 启用 docsify ([7c81c0b](https://github.com/snolab/CapsLockX/commit/7c81c0b172afdff8d74496bbca9e7e9070f17cb8))
- 时间戳指令标准化 ([3cdfedc](https://github.com/snolab/CapsLockX/commit/3cdfedc3973ac601e1d5c1110651c89a41eded1f))
- 用 ConfigGet 防止触发自动重载 ([1b0585e](https://github.com/snolab/CapsLockX/commit/1b0585ef023fff8e9598ce470f03458298802255))
- 重载权限优化 ([40107c1](https://github.com/snolab/CapsLockX/commit/40107c1b592bab4a0ce77277ca30620d8a4035ea))

## [1.16.3](https://github.com/snomiao/CapsLockX/compare/v1.16.2...v1.16.3) (2021-04-17)

### Bug Fixes

- auto reload when config changed ([e8b1840](https://github.com/snomiao/CapsLockX/commit/e8b184087832d625d15deeedc5daf7b1a1981f81))

## [1.16.2](https://github.com/snomiao/CapsLockX/compare/v1.16.1...v1.16.2) (2021-04-17)

### Bug Fixes

- working dir ([e4333ab](https://github.com/snomiao/CapsLockX/commit/e4333abed42baa7f751ca02102753f67b40117ca))

## [1.16.1](https://github.com/snomiao/CapsLockX/compare/v1.16.0...v1.16.1) (2021-04-17)

# [1.16.0](https://github.com/snomiao/CapsLockX/compare/v1.15.3...v1.16.0) (2021-04-17)

### Bug Fixes

- disable gitee and gitlab 仓库包 ([f5f4023](https://github.com/snomiao/CapsLockX/commit/f5f402374d91f78b9adcf2ac47d9cbc9d694b32e))
- ignore user/ ([4209631](https://github.com/snomiao/CapsLockX/commit/4209631151f78edc21331b5060afc0fa1c05f476))
- tray version number ([495d217](https://github.com/snomiao/CapsLockX/commit/495d2176b9937af957d80e63b48446b0907fadf3))

### Features

- 优化提权询问流程、增加配置保存自动重载功能 ([25c3c63](https://github.com/snomiao/CapsLockX/commit/25c3c635761fa74d256f52ed14fa81359202cdeb))

## <small>1.15.3 (2021-04-16)</small>

- chore:versioning ([af261ab](https://github.com/snomiao/CapsLockX/commit/af261ab))
- fix: 配置文件编码清洗优化 ([71c79d1](https://github.com/snomiao/CapsLockX/commit/71c79d1))

## <small>1.15.2 (2021-04-16)</small>

- chore:versioning ([91d2697](https://github.com/snomiao/CapsLockX/commit/91d2697))
- chore: build patch ([6bf7b68](https://github.com/snomiao/CapsLockX/commit/6bf7b68))
- chore: modified start and build ([d07c75b](https://github.com/snomiao/CapsLockX/commit/d07c75b))
- chore: remove cleanup ([f0f4dbe](https://github.com/snomiao/CapsLockX/commit/f0f4dbe))
- doc: 定时任务 ([00c2ea5](https://github.com/snomiao/CapsLockX/commit/00c2ea5))
- fix: 定时任务默认禁用 [有一个难以复现的 bug・Issue #17・snolab/CapsLockX](https://github.com/snolab/CapsLockX/issues/ "[181dd03](https://github.com/snomiao/CapsLockX/commit/181dd03"), closes [#17](https://github.com/snomiao/CapsLockX/issues/17)

## <small>1.15.1 (2021-04-16)</small>

- chore:versioning ([ebbca34](https://github.com/snomiao/CapsLockX/commit/ebbca34))
- doc ([cd5d633](https://github.com/snomiao/CapsLockX/commit/cd5d633))
- fix: 空格键长按还原输出空格功能 ([91cef7f](https://github.com/snomiao/CapsLockX/commit/91cef7f))

## 1.15.0 (2021-04-16)

- chore:versioning ([bfe606f](https://github.com/snomiao/CapsLockX/commit/bfe606f))
- doc ([e4092c2](https://github.com/snomiao/CapsLockX/commit/e4092c2))
- doc ([662180b](https://github.com/snomiao/CapsLockX/commit/662180b))
- doc ([2d6cca9](https://github.com/snomiao/CapsLockX/commit/2d6cca9))
- readme 补充 ([ca0217e](https://github.com/snomiao/CapsLockX/commit/ca0217e))
- stage ([431b59c](https://github.com/snomiao/CapsLockX/commit/431b59c))
- update ahk ([705b20b](https://github.com/snomiao/CapsLockX/commit/705b20b))
- UPDATE CORE and add btt ([7889362](https://github.com/snomiao/CapsLockX/commit/7889362))
- doc: X 关掉窗口 ([22ba6fb](https://github.com/snomiao/CapsLockX/commit/22ba6fb))
- doc: 太长不看 ([0359a0d](https://github.com/snomiao/CapsLockX/commit/0359a0d))
- doc: 简介 ([6c5a1d5](https://github.com/snomiao/CapsLockX/commit/6c5a1d5))
- fix: 优化帮助界面 ([16cdab2](https://github.com/snomiao/CapsLockX/commit/16cdab2))
- fix: 移除无更新提示 ([9cbbc27](https://github.com/snomiao/CapsLockX/commit/9cbbc27))
- fix: 讯飞语音输入法切换路径读取和窗口点击切换修复 ([759748e](https://github.com/snomiao/CapsLockX/commit/759748e))
- fix: 配置文件编辑 CapsLockXMode ([e8b2a82](https://github.com/snomiao/CapsLockX/commit/e8b2a82))
- chore: clean ([705becf](https://github.com/snomiao/CapsLockX/commit/705becf))

## <small>1.14.37 (2021-04-15)</small>

- chore:versioning ([2e95779](https://github.com/snomiao/CapsLockX/commit/2e95779))
- fix: || ([ee2687a](https://github.com/snomiao/CapsLockX/commit/ee2687a))

## <small>1.14.36 (2021-04-15)</small>

- chore:versioning ([a71d8b6](https://github.com/snomiao/CapsLockX/commit/a71d8b6))
- format ([c5319b7](https://github.com/snomiao/CapsLockX/commit/c5319b7))
- doc: update github link ([4e03eae](https://github.com/snomiao/CapsLockX/commit/4e03eae))
- doc: 滚轮自动滚动 ([5f2aae0](https://github.com/snomiao/CapsLockX/commit/5f2aae0))
- feat: 滚轮自动滚动 ([5fbbc38](https://github.com/snomiao/CapsLockX/commit/5fbbc38))

## <small>1.14.35 (2021-04-13)</small>

- chore:versioning ([275ce7d](https://github.com/snomiao/CapsLockX/commit/275ce7d))

## <small>1.14.34 (2021-04-13)</small>

- chore:versioning ([d4a2ae9](https://github.com/snomiao/CapsLockX/commit/d4a2ae9))
- chore: 修复打包 ([3d713a7](https://github.com/snomiao/CapsLockX/commit/3d713a7))

## <small>1.14.33 (2021-04-13)</small>

- chore:versioning ([f1a9e43](https://github.com/snomiao/CapsLockX/commit/f1a9e43))
- chore: disable Github 包发布 ([ad9aaec](https://github.com/snomiao/CapsLockX/commit/ad9aaec))

## <small>1.14.32 (2021-04-13)</small>

- chore:versioning ([f16488f](https://github.com/snomiao/CapsLockX/commit/f16488f))
- doc ([9cc8bff](https://github.com/snomiao/CapsLockX/commit/9cc8bff))
- sync docs ([3e9b9b7](https://github.com/snomiao/CapsLockX/commit/3e9b9b7))
- chore: disable unreachable gitee ([7424e9f](https://github.com/snomiao/CapsLockX/commit/7424e9f))
- chore: fix copy as CapsLockX-latest.zip ([2992e3b](https://github.com/snomiao/CapsLockX/commit/2992e3b))
- chore: seperate workflows ([89240f2](https://github.com/snomiao/CapsLockX/commit/89240f2))

## <small>1.14.31 (2021-04-13)</small>

- chore:versioning ([eb304a4](https://github.com/snomiao/CapsLockX/commit/eb304a4))
- doc ([0f8e292](https://github.com/snomiao/CapsLockX/commit/0f8e292))
- doc ([6ac326c](https://github.com/snomiao/CapsLockX/commit/6ac326c))
- doc ([c29fc58](https://github.com/snomiao/CapsLockX/commit/c29fc58))
- docs ([36bbce9](https://github.com/snomiao/CapsLockX/commit/36bbce9))
- chore: CI_TEST ([539ae48](https://github.com/snomiao/CapsLockX/commit/539ae48))
- chore: publish as CapsLockX-latest.zip ([3b397b2](https://github.com/snomiao/CapsLockX/commit/3b397b2))
- chore: remove snomiao/CapsLockX.git ([d693ddf](https://github.com/snomiao/CapsLockX/commit/d693ddf))
- fix: 双击 Ctrl+Alt+Shift 后置当前窗口时，自动激活任务栏。 ([8feea0d](https://github.com/snomiao/CapsLockX/commit/8feea0d))
- fix: 观察到 r up 和 f Up 偶尔其中一个会随机失效，原因不明，尝试修复 ([d092f5e](https://github.com/snomiao/CapsLockX/commit/d092f5e))

## <small>1.14.30 (2021-04-12)</small>

- chore:versioning ([dd151fa](https://github.com/snomiao/CapsLockX/commit/dd151fa))
- debug-done ([377ff04](https://github.com/snomiao/CapsLockX/commit/377ff04))
- fix npm ignore ([5f8d832](https://github.com/snomiao/CapsLockX/commit/5f8d832))
- ignore tgz ([a2eed8e](https://github.com/snomiao/CapsLockX/commit/a2eed8e))
- chore: add VERIFICATION for chocolatey ([835b932](https://github.com/snomiao/CapsLockX/commit/835b932))
- chore: package-test ([c066895](https://github.com/snomiao/CapsLockX/commit/c066895))
- doc: 安装方式 ([971522a](https://github.com/snomiao/CapsLockX/commit/971522a))

## <small>1.14.29 (2021-04-12)</small>

- chore:versioning ([7055434](https://github.com/snomiao/CapsLockX/commit/7055434))
- doc ([dcfbc1f](https://github.com/snomiao/CapsLockX/commit/dcfbc1f))
- chore: versioning 过长文档 CDATA 包装 ([c2586f6](https://github.com/snomiao/CapsLockX/commit/c2586f6))

## <small>1.14.28 (2021-04-12)</small>

- chore:versioning ([7617e98](https://github.com/snomiao/CapsLockX/commit/7617e98))
- chore: debug name workflow ([bf771d6](https://github.com/snomiao/CapsLockX/commit/bf771d6))
- chore: enable_jekyll: true ([1346b00](https://github.com/snomiao/CapsLockX/commit/1346b00))
- chore: workflow debug ([1815aab](https://github.com/snomiao/CapsLockX/commit/1815aab))

## <small>1.14.27 (2021-04-12)</small>

- chore:versioning ([ecb403d](https://github.com/snomiao/CapsLockX/commit/ecb403d))
- chore: fix: The workflow is not valid. Job chocolatey depends on unknown job release. ([30241fe](https://github.com/snomiao/CapsLockX/commit/30241fe))

## <small>1.14.26 (2021-04-12)</small>

- chore:versioning ([6dd21c7](https://github.com/snomiao/CapsLockX/commit/6dd21c7))
- fix typo ([13318e9](https://github.com/snomiao/CapsLockX/commit/13318e9))
- fix: npm ignores for unacceptable content ([553ad94](https://github.com/snomiao/CapsLockX/commit/553ad94))
- chore: seprate github-publish ([1f47ce3](https://github.com/snomiao/CapsLockX/commit/1f47ce3))

## <small>1.14.25 (2021-04-12)</small>

- chore:versioning ([89e8326](https://github.com/snomiao/CapsLockX/commit/89e8326))
- chore: versioning ([aa66330](https://github.com/snomiao/CapsLockX/commit/aa66330))

## <small>1.14.24 (2021-04-12)</small>

- chore:versioning ([2d11382](https://github.com/snomiao/CapsLockX/commit/2d11382))
- chore: chocolatey setup ([5dd66fe](https://github.com/snomiao/CapsLockX/commit/5dd66fe))

## <small>1.14.23 (2021-04-11)</small>

- chore:versioning ([99ea551](https://github.com/snomiao/CapsLockX/commit/99ea551))
- chore: format and CI configuing ([9112511](https://github.com/snomiao/CapsLockX/commit/9112511))

## <small>1.14.22 (2021-04-11)</small>

- chore:versioning ([6aee8d4](https://github.com/snomiao/CapsLockX/commit/6aee8d4))
- chore: fix ignores ([9a6fc11](https://github.com/snomiao/CapsLockX/commit/9a6fc11))

## <small>1.14.21 (2021-04-11)</small>

- chore:versioning ([e6b497a](https://github.com/snomiao/CapsLockX/commit/e6b497a))
- chore: fix lower case for workflow ([b8c07ff](https://github.com/snomiao/CapsLockX/commit/b8c07ff))

## <small>1.14.20 (2021-04-11)</small>

- chore:versioning ([8b1acdb](https://github.com/snomiao/CapsLockX/commit/8b1acdb))
- chore: remove branches trigger ([921798f](https://github.com/snomiao/CapsLockX/commit/921798f))
- chore: Upload binaries to release ([b837a4f](https://github.com/snomiao/CapsLockX/commit/b837a4f))

## <small>1.14.19 (2021-04-11)</small>

- chore:versioning ([06b2330](https://github.com/snomiao/CapsLockX/commit/06b2330))
- chore: seprate package ([00c1b05](https://github.com/snomiao/CapsLockX/commit/00c1b05))

## <small>1.14.18 (2021-04-11)</small>

- chore:versioning ([a35ee10](https://github.com/snomiao/CapsLockX/commit/a35ee10))
- chore: ci for zip ([d91e945](https://github.com/snomiao/CapsLockX/commit/d91e945))
- chore: fix choco ([ebe3ce7](https://github.com/snomiao/CapsLockX/commit/ebe3ce7))
- chore: publish workflow for master ([e7d542e](https://github.com/snomiao/CapsLockX/commit/e7d542e))
- chore: remove git sync ([6fec6b5](https://github.com/snomiao/CapsLockX/commit/6fec6b5))

## <small>1.14.16 (2021-04-11)</small>

- chore:versioning ([b80eff9](https://github.com/snomiao/CapsLockX/commit/b80eff9))
- chore:versioning ([ec07fa8](https://github.com/snomiao/CapsLockX/commit/ec07fa8))
- chore:versioning ([635817a](https://github.com/snomiao/CapsLockX/commit/635817a))
- chore:versioning ([fa1f1a6](https://github.com/snomiao/CapsLockX/commit/fa1f1a6))
- chore:versioning ([717f2f1](https://github.com/snomiao/CapsLockX/commit/717f2f1))
- fix: ([4630ce4](https://github.com/snomiao/CapsLockX/commit/4630ce4))
- refactor ([26b7836](https://github.com/snomiao/CapsLockX/commit/26b7836))
- versioning ([f3ae941](https://github.com/snomiao/CapsLockX/commit/f3ae941))
- versioning ([20345d7](https://github.com/snomiao/CapsLockX/commit/20345d7))
- chore: delay changelog ([e36a2ea](https://github.com/snomiao/CapsLockX/commit/e36a2ea))
- chore: fix: npm run version:changelog ([87677b3](https://github.com/snomiao/CapsLockX/commit/87677b3))
- chore: package chore ([e1d7ff3](https://github.com/snomiao/CapsLockX/commit/e1d7ff3))
- chore: version sync and commit ([8e34c73](https://github.com/snomiao/CapsLockX/commit/8e34c73))
- chore: versioning ([5ec7479](https://github.com/snomiao/CapsLockX/commit/5ec7479))
- chore: 简化 github actions ([bce999b](https://github.com/snomiao/CapsLockX/commit/bce999b))
- fix: remove default task ([f0cb7ce](https://github.com/snomiao/CapsLockX/commit/f0cb7ce))

## <small>1.14.12 (2021-04-11)</small>

- chore: package chore ([e1d7ff3](https://github.com/snomiao/CapsLockX/commit/e1d7ff3))
- chore: 简化 github actions ([bce999b](https://github.com/snomiao/CapsLockX/commit/bce999b))
- fix: ([4630ce4](https://github.com/snomiao/CapsLockX/commit/4630ce4))
- refactor ([26b7836](https://github.com/snomiao/CapsLockX/commit/26b7836))
- versioning ([f3ae941](https://github.com/snomiao/CapsLockX/commit/f3ae941))
- versioning ([20345d7](https://github.com/snomiao/CapsLockX/commit/20345d7))
- fix: remove default task ([f0cb7ce](https://github.com/snomiao/CapsLockX/commit/f0cb7ce))

## [1.14.10](https://github.com/snomiao/CapsLockX/compare/v1.14.9...v1.14.10) (2021-04-11)

### Bug Fixes

- 升级 git push 方式：合并 remote ([c8c40a8](https://github.com/snomiao/CapsLockX/commit/c8c40a84071c63bd2f7f94da5852b3cc51db79a5))

## [1.14.9](https://github.com/snomiao/CapsLockX/compare/v1.14.8...v1.14.9) (2021-04-11)

### Bug Fixes

- 使用进程名 AHK ([d348514](https://github.com/snomiao/CapsLockX/commit/d348514e57218d789c8e46e72b3d059f6b2edc9c))
- 修复会清掉配置的 bug ([790d5b4](https://github.com/snomiao/CapsLockX/commit/790d5b4450feae0616c970130e66b2924641bdf0))
- 完善配置锁 ([654d201](https://github.com/snomiao/CapsLockX/commit/654d201a1469f35c5eb279e0fc78c39e499658a8))
- 番茄报时配置修复 ([542e3af](https://github.com/snomiao/CapsLockX/commit/542e3af23740b354b8e2c02ae73b8c1480e345c7))

## [1.14.8](https://github.com/snomiao/CapsLockX/compare/v1.14.5...v1.14.8) (2021-04-10)

### Bug Fixes

- changelog ([99328b1](https://github.com/snomiao/CapsLockX/commit/99328b120510ccb6a68f560e05977696b80078c0))
- OneNote2016 按回车后 1 秒内，如果出现了安全警告窗口，则自动按 Yes ([f581142](https://github.com/snomiao/CapsLockX/commit/f581142c16797c255e3671d494e7b970fa9efd18))
- 优化滚动、清除标签 ([e83ec2a](https://github.com/snomiao/CapsLockX/commit/e83ec2a0a7e54ffc6cd4108996c0245cc61ff109))
- 修复定时任务时间间隔 ([a09030a](https://github.com/snomiao/CapsLockX/commit/a09030ac62a57d0f15ea08f05eb7ccf83d94596e))
- 修复鼠标按键加 ctrl ([4a145b1](https://github.com/snomiao/CapsLockX/commit/4a145b14418889b60fd8cc959b48b574b59861eb))
- 在 OneNote 笔记内部直接 SendEvent 上下方向键无反应， 故使用 ControlSend ([6b1db7e](https://github.com/snomiao/CapsLockX/commit/6b1db7e38547c7409486ed3c22156ac430ec6989))
- 模拟中键将暂停滚动 ([3e1fe75](https://github.com/snomiao/CapsLockX/commit/3e1fe75294d29bedd3baf2fda778e8a133e8b23e))
- 滚动模拟鲁棒性增强、调整滚动热键冲突、简化中键触发逻辑 ([29a72bb](https://github.com/snomiao/CapsLockX/commit/29a72bba5a13d1566e419893c35ac0fd05a17e61))
- 调整鼠标模拟速度默认配置 ([26b8cf4](https://github.com/snomiao/CapsLockX/commit/26b8cf42957e8864755801de0676a7c6e92ed643))
- 锁屏息屏优化 ([5fc30d9](https://github.com/snomiao/CapsLockX/commit/5fc30d9bbed25aed573eda2154a419643a961b94))

## [1.14.7](https://github.com/snomiao/CapsLockX/compare/v1.14.5...v1.14.7) (2021-04-07)

### Bug Fixes

- 优化滚动、清除标签 ([e83ec2a](https://github.com/snomiao/CapsLockX/commit/e83ec2a0a7e54ffc6cd4108996c0245cc61ff109))
- 修复定时任务时间间隔 ([a09030a](https://github.com/snomiao/CapsLockX/commit/a09030ac62a57d0f15ea08f05eb7ccf83d94596e))
- 修复鼠标按键加 ctrl ([4a145b1](https://github.com/snomiao/CapsLockX/commit/4a145b14418889b60fd8cc959b48b574b59861eb))
- 调整鼠标模拟速度默认配置 ([26b8cf4](https://github.com/snomiao/CapsLockX/commit/26b8cf42957e8864755801de0676a7c6e92ed643))

## [1.14.5](https://github.com/snomiao/CapsLockX/compare/v1.14.4...v1.14.5) (2021-04-03)

### Bug Fixes

- CapsLockX 定时任务提高时间精度 ([c969651](https://github.com/snomiao/CapsLockX/commit/c96965183fe12ac40c95a332256a18f76ba0b8c1))
- KeyWait 错误处理 ([29e5449](https://github.com/snomiao/CapsLockX/commit/29e54495a9b9d951f35052a9ec6e564ca54c53a9))
- OneNote 2016 外链功能排序增强 ([534cc45](https://github.com/snomiao/CapsLockX/commit/534cc453e49b30d84592e2e3f7e73b655f841ab9))
- 优化后置远程桌面窗口的逻辑 ([7832d67](https://github.com/snomiao/CapsLockX/commit/7832d67273a2c0176605ed882513adbfb50e6538))
- 修复版本比较 ([0f31b8b](https://github.com/snomiao/CapsLockX/commit/0f31b8b58a081e77e57f8820cab77c7fbbe2019e))
- 自动更新完善 ([04f6f69](https://github.com/snomiao/CapsLockX/commit/04f6f6982a743b1ab4a1c37b7ecac36c09e48f19))
- 自动更新防多开 ([a14e339](https://github.com/snomiao/CapsLockX/commit/a14e3391288bd7103478a6f760bbe5dc9dbd75b8))
- 解决配置文件编码问题 ([90af027](https://github.com/snomiao/CapsLockX/commit/90af027751f53e388f0c106c68ba0aa3cebc1c56))
- 解决配置文件编码问题，使用 UTF-16 编码编写 ini ([fe3bf32](https://github.com/snomiao/CapsLockX/commit/fe3bf326e75b9c915242e256ab292107ba3683c5))

## [1.14.4](https://github.com/snomiao/CapsLockX/compare/v1.14.3...v1.14.4) (2021-03-31)

### Bug Fixes

- 修复 T\_使用番茄报时 选项 ([d0c176c](https://github.com/snomiao/CapsLockX/commit/d0c176c4faebc7a340ee685d0d895f2f89367fa0))
- 修改 CapsLockX\_更新提示 ([e366247](https://github.com/snomiao/CapsLockX/commit/e366247b5a0b3b2edcc0e0a10180bef7e09ca6bd))
- 删掉意外出现的配置文件 ([b51e79d](https://github.com/snomiao/CapsLockX/commit/b51e79d3af1393ad906e949595b6d36ecc08b718))
- 按住其它键的时候 不触发 CapsLockX 避免影响打字 ([3daab90](https://github.com/snomiao/CapsLockX/commit/3daab90391aa1e66b9f929f508d7f9844d2495bb))

## [1.14.3](https://github.com/snomiao/CapsLockX/compare/v1.14.2...v1.14.3) (2021-03-28)

### Bug Fixes

- 添加 github publish 工作流 ([10b4e22](https://github.com/snomiao/CapsLockX/commit/10b4e22f707db41ab980d67aca15d7b2320729f2))

## [1.14.2](https://github.com/snomiao/CapsLockX/compare/v1.14.1...v1.14.2) (2021-03-28)

### Bug Fixes

- gitsync ([274fd57](https://github.com/snomiao/CapsLockX/commit/274fd5748fe14743b8e0e55aa6dd6d364c79e7c9))

## [1.14.1](https://github.com/snomiao/CapsLockX/compare/v1.14.0...v1.14.1) (2021-03-28)

### Bug Fixes

- gitpush ([1897e09](https://github.com/snomiao/CapsLockX/commit/1897e09ff67b2f9cb985ae7dbc2bac83ce105ea5))

# [1.14.0](https://github.com/snomiao/CapsLockX/compare/v1.13.1...v1.14.0) (2021-03-28)

### Bug Fixes

- ActivateLastFlashWindow 键位修改 ([922664f](https://github.com/snomiao/CapsLockX/commit/922664f2a67010cfa5f42630248926066d2ad230))
- rename npm run gitpush ([fa89220](https://github.com/snomiao/CapsLockX/commit/fa89220c9d2cd39b1fbf5b17df852d3400521c08))
- 修复根目录 readme 图片显示问题 ([523b861](https://github.com/snomiao/CapsLockX/commit/523b861cd1f3a99456f48c27258a35156c99459c))
- 模块加载 robust 增强 ([fa8d84d](https://github.com/snomiao/CapsLockX/commit/fa8d84d7df1254c160ab269af656d92d66c2d0da))

### Features

- 增加定时任务 ([26e729e](https://github.com/snomiao/CapsLockX/commit/26e729e711ed78a91f6f82af912af59eb1d612f0))
- 自动更新模块原型完成、大面积重构、配置文档优化、 ([415e7ac](https://github.com/snomiao/CapsLockX/commit/415e7ace5bdd3e3acd5f034d8c7018c50c2f4a40))

## [1.13.1](https://github.com/snomiao/CapsLockX/compare/v1.12.0...v1.13.1) (2021-03-26)

### Bug Fixes

- remove ] & [:: LWin ([1e0cedf](https://github.com/snomiao/CapsLockX/commit/1e0cedf9d677c51e2816896b52f5d2384f79aaba))
- update ignores ([5a65b45](https://github.com/snomiao/CapsLockX/commit/5a65b45c4036df5df8f3c97788ed4531ef6c2042))

### Features

- 展开当前关键词的相关页面链接 ([96cfa00](https://github.com/snomiao/CapsLockX/commit/96cfa00501194f84fc6c81f689e1b696c2eb7309))
