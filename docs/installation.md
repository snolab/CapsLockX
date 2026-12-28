# CapsLockX Installation Guide

## Quick Install (one-liner)

### macOS / Linux

```bash
curl -fsSL https://raw.githubusercontent.com/snolab/CapsLockX/beta/scripts/install.sh | bash
```

### Windows (PowerShell)

```powershell
irm https://raw.githubusercontent.com/snolab/CapsLockX/beta/scripts/install.ps1 | iex
```

## Download from GitHub Releases

Latest release: <https://github.com/snolab/CapsLockX/releases>

### Windows

| File | Description |
|------|-------------|
| `CapsLockX-setup-windows-x86_64.exe` | **Recommended.** NSIS installer — adds to PATH, Start Menu, and Add/Remove Programs. |
| `CapsLockX-portable-windows-x86_64.zip` | Portable zip with `clx.exe`, `install.ps1`, and `uninstall.ps1`. |

**Setup.exe** installs to `%LOCALAPPDATA%\CapsLockX` and registers in Add/Remove Programs for clean uninstall.

**Portable zip**: extract anywhere and run `clx.exe`, or run `install.ps1` to install to the default location.

### macOS

| File | Description |
|------|-------------|
| `CapsLockX-<version>-macos-arm64.pkg` | **Recommended for Apple Silicon.** Installs `CapsLockX.app` in Applications. |
| `CapsLockX-<version>-macos-x86_64.pkg` | **Recommended for Intel.** The same for Intel Macs. |
| `CapsLockX-<version>-macos-*.zip` | The app without an installer. |
| `CapsLockX-setup-macos-arm64.dmg` | The `clx` program with voice and AI, without the app. |
| `CapsLockX-portable-macos-arm64.tar.gz` | A small `clx` program without voice and AI. |

These need macOS 13.4 or later.

After installing, grant **Accessibility** permission:
> System Settings → Privacy & Security → Accessibility → enable `clx`

Released binaries are ad-hoc signed, so macOS ties the permission to one version. After an update the CapsLockX app removes its own old entry and asks again.

### Linux

| File | Description |
|------|-------------|
| `CapsLockX-setup-linux-x86_64.deb` | **Recommended for Debian/Ubuntu.** Installs `clx` to `/usr/local/bin/`. |
| `CapsLockX-portable-linux-x86_64.tar.gz` | Tarball with `clx` binary and `install.sh`. |

```bash
# Debian/Ubuntu
sudo dpkg -i CapsLockX-setup-linux-x86_64.deb

# Or manual install
tar xzf CapsLockX-portable-linux-x86_64.tar.gz
sudo cp CapsLockX-*/clx /usr/local/bin/
```

The Linux packages need glibc 2.39 or later, for example Ubuntu 24.04.

Linux requires `evdev` access. Run as root or add your user to the `input` group:
```bash
sudo usermod -aG input $USER
# Log out and back in for the group change to take effect
```

## Install a specific version

```bash
# Unix
curl -fsSL .../install.sh | CLX_VERSION=v2.2.0-beta.4 bash

# Windows
$env:CLX_VERSION="v2.2.0-beta.4"; irm .../install.ps1 | iex
```

## Build from source

```bash
git clone https://github.com/snolab/CapsLockX.git
cd CapsLockX

# macOS
./build.sh

# Windows
cd rs && cargo build -p capslockx-windows --release
# Binary: rs/target/release/clx.exe

# Linux
cd rs && cargo build -p capslockx-linux --release
# Binary: rs/target/release/capslockx
```

## Uninstall

### Windows
- **Setup.exe**: Control Panel → Add/Remove Programs → CapsLockX → Uninstall
- **Portable**: run `uninstall.ps1` or delete the folder and remove from PATH

### macOS / Linux
```bash
sudo rm /usr/local/bin/clx
```

### Debian/Ubuntu
```bash
sudo dpkg -r capslockx
```
