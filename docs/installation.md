# CapsLockX Installation Guide

This page is about version 2.1.2, the newest stable release. All files are on the [releases page](https://github.com/snolab/CapsLockX/releases/latest).

To install with one line instead, see [One-line install](#one-line-install). npm and Chocolatey are not usable at the moment.

| You have | Download |
|---|---|
| Windows 10 or 11, 64 bit (x86_64) | [CapsLockX-setup-windows-x86_64.exe](https://github.com/snolab/CapsLockX/releases/latest/download/CapsLockX-setup-windows-x86_64.exe) |
| Windows, without installation | [CapsLockX-portable-windows-x86_64.zip](https://github.com/snolab/CapsLockX/releases/latest/download/CapsLockX-portable-windows-x86_64.zip) |
| Mac with Apple chip | [CapsLockX-2.1.2-macos-arm64.pkg](https://github.com/snolab/CapsLockX/releases/download/v2.1.2/CapsLockX-2.1.2-macos-arm64.pkg) |
| Mac with Intel chip | [CapsLockX-2.1.2-macos-x86_64.pkg](https://github.com/snolab/CapsLockX/releases/download/v2.1.2/CapsLockX-2.1.2-macos-x86_64.pkg) |
| Linux, x86_64 (experimental) | [CapsLockX-setup-linux-x86_64.deb](https://github.com/snolab/CapsLockX/releases/latest/download/CapsLockX-setup-linux-x86_64.deb) |

The old AutoHotkey program (1.x, Windows only) is in the [release v1.35.0](https://github.com/snolab/CapsLockX/releases/tag/v1.35.0). It is no longer developed, so please take 2.x for a new installation.

Something does not work? See [Help](help.md).

## One-line install

These scripts install the version that was released last, **pre-releases included**. Run the same line again to update.

macOS and Linux, in a terminal:

```bash
curl -fsSL https://raw.githubusercontent.com/snolab/CapsLockX/beta/scripts/install.sh | bash
```

Windows, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/snolab/CapsLockX/beta/scripts/install.ps1 | iex
```

| System | What the script does |
|---|---|
| macOS | puts the app into the Applications folder and the command `clx` into `/usr/local/bin`. It may ask for your password. Then start CapsLockX and [give the permission](#permissions). |
| Linux | puts `clx` into `/usr/local/bin`. It may ask for your password. The limits and the permission rule in [Linux](#linux) apply here too. |
| Windows | installs to `%LOCALAPPDATA%\CapsLockX`, adds this folder to your `PATH` and CapsLockX to the Start menu. It needs no administrator rights. It ends a CapsLockX that runs from there and replaces the whole folder. |

To choose a version, set `CLX_VERSION` to its tag. On macOS and Linux put it before `bash`:

```bash
curl -fsSL https://raw.githubusercontent.com/snolab/CapsLockX/beta/scripts/install.sh | CLX_VERSION=v2.1.2 bash
```

On Windows run `$env:CLX_VERSION = "v2.1.2"` first.

## Windows

1. Start the downloaded `.exe`. It needs no administrator rights. It installs to `%LOCALAPPDATA%\CapsLockX` and adds CapsLockX to the Start menu and to the list of installed apps.
2. Windows may show "Windows protected your PC". CapsLockX has no paid signing certificate yet, so Windows does not know the publisher. If you got the file from the releases page above, choose **More info**, then **Run anyway**.
3. Start CapsLockX from the Start menu. Its icon appears next to the clock.

Portable zip: extract it anywhere and start `clx.exe`. Do not use the `install.ps1` in the zip, it looks for a file that does not exist any more.

## macOS

You need macOS 13.4 or later.

1. Open the downloaded `.pkg`. macOS blocks it, because CapsLockX has no paid Apple certificate yet, so Apple has not checked the file. If you got it from the releases page above, open **System Settings → Privacy & Security**, scroll down and choose **Open Anyway**.
2. Start CapsLockX from the Applications folder. If macOS blocks it again, choose **Open Anyway** again.
3. Give the permission to control the keyboard, see the next section.

There are other files for the Mac. The `.zip` holds the same app. The `.dmg` and the `.tar.gz` are for Apple chips only and hold a bare program for the terminal, not an app. The `.tar.gz` has no voice and no chat. The `.dmg` has the voice part, but its chat does not work.

### Permissions

All of them are in **System Settings → Privacy & Security**.

| Permission | What for |
|---|---|
| Accessibility | always. CapsLockX cannot see or press keys without it. |
| Microphone | only for voice input. macOS asks when you speak for the first time. It names CapsLockX, although [otoji](https://github.com/snomiao/otoji) opens the microphone, because CapsLockX starts otoji. |
| Screen Recording | only for pictures and `? ocr` of `clx-do`, for `clx ocr`, and for voice input if a language model improves its text: it is told what is on the screen |

If you run `clx ocr` in a terminal, macOS asks for the permission of your terminal app. For `clx-do` it is always CapsLockX that needs it.

Newer versions of macOS use other names for Accessibility:

| Your macOS | Name of the permission |
|---|---|
| up to 26 | Accessibility |
| 27.0 to 27.2 | Device Control and Data Access |
| 27.3 and later | System & App Protection Override |

On macOS 27.3 and later the system shows several warnings and asks for your password. A keyboard tool needs the full permission, "Choose Apps" is not enough. A permission that you gave before the update stays.

After an update of CapsLockX the permission may be lost, because macOS ties it to one exact build. [Help](help.md#permission-given-but-nothing-works) says what to do.

### The commands `clx` and `clx-do`

The one-line install adds the command `clx`, and after 2.2.0-beta.8 also [`clx-do`](https://capslockx.com/clx-lang/) for scripts and AI agents. The `.pkg` and the `.zip` do not. With them, use the full path:

```bash
/Applications/CapsLockX.app/Contents/MacOS/clx --help
```

`clx ocr` also needs Python 3 with the package `pyobjc-framework-Vision`.

## Linux

The Linux version is experimental:

- Up to 2.2.0-beta.8, digits, `Esc` and punctuation keys cannot be typed while it runs.
- Up to 2.2.0-beta.8, scrolling is much too fast.
- Window keys, virtual desktops, voice and AI do nothing. See the [key table](keys.md).
- It needs glibc 2.39 or later, for example Ubuntu 24.04. It does not start on Debian 12 or Ubuntu 22.04.

```bash
sudo dpkg -i CapsLockX-setup-linux-x86_64.deb
```

Or without a package, with [CapsLockX-portable-linux-x86_64.tar.gz](https://github.com/snolab/CapsLockX/releases/latest/download/CapsLockX-portable-linux-x86_64.tar.gz):

```bash
tar xzf CapsLockX-portable-linux-x86_64.tar.gz
sudo cp CapsLockX-*/clx* /usr/local/bin/
```

CapsLockX reads the keyboard and creates a virtual one, and your user needs the right to do both. Create the file `/etc/udev/rules.d/99-capslockx.rules`:

```
KERNEL=="uinput", SUBSYSTEM=="misc", GROUP="input", MODE="0660"
KERNEL=="event[0-9]*", SUBSYSTEM=="input", GROUP="input", MODE="0660"
```

Then load the rules and join the group:

```bash
sudo udevadm control --reload-rules && sudo udevadm trigger
sudo usermod -aG input $USER
# Log out and back in for the group change to take effect
```

From then on **every program that you start can read your keyboard**, not only CapsLockX. If you do not want that, do not use the Linux version yet.

Start it with `clx` in a terminal. `Ctrl+C` in that terminal ends it.

## Build from source

You need [Rust](https://rustup.rs).

```bash
git clone --filter=blob:none https://github.com/snolab/CapsLockX.git   # leaves out old large files
cd CapsLockX

# macOS: checks the tools, then builds, signs and starts the app
./scripts/setup-mac.sh

# Windows
cd rs && cargo build -p capslockx-windows -p clx-ipc --release
# Binaries: rs/target/release/clx.exe, and clx-do.exe beside it

# Linux
cd rs && cargo build -p capslockx-linux --release
# Binary: rs/target/release/capslockx
```

## Uninstall

End CapsLockX first: choose **Quit** in the menu of its icon, on Linux press `Ctrl+C` in its terminal.

[Privacy](privacy.md) lists every place where CapsLockX keeps data.

### Windows

- **Setup.exe**: Settings → Apps → CapsLockX → Uninstall.
- **Portable zip**: delete the folder.
- **One-line install**: delete the folder `%LOCALAPPDATA%\CapsLockX` and the CapsLockX entry in the Start menu, and take the folder out of your `PATH`.

Two things stay. Delete them yourself if you want them gone:

- your settings: the folder `%APPDATA%\CapsLockX`
- the start at login, if you switched it on. Run this in a terminal as administrator:

  ```powershell
  schtasks /delete /tn CapsLockX_Rust /f
  ```

### macOS

1. Delete `CapsLockX` from the Applications folder. After a one-line install also run `sudo rm -f /usr/local/bin/clx /usr/local/bin/clx-do`.
2. Delete the settings, recordings, speech models and logs. Leave out the last line if you use otoji without CapsLockX too:

   ```bash
   rm -f ~/Library/LaunchAgents/com.snomiao.capslockx.plist
   rm -rf ~/Library/Application\ Support/CapsLockX ~/.capslockx ~/Library/Caches/capslockx ~/Library/Logs/CapsLockX
   rm -rf ~/Library/Application\ Support/otoji ~/.cache/otoji
   ```

3. Remove CapsLockX from the lists in **System Settings → Privacy & Security**.
4. Restart the Mac. That removes the temporary files and the old log.

### Linux

```bash
sudo dpkg -r capslockx                           # installed from the .deb
sudo rm -f /usr/local/bin/clx /usr/local/bin/clx-do   # installed from the .tar.gz or with one line
sudo rm /etc/udev/rules.d/99-capslockx.rules
sudo gpasswd -d $USER input                      # leave the input group
```
