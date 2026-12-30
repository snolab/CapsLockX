#!/bin/bash
# Build CapsLockX, sign, and auto-restart.
set -e
# The oldest macOS, the same number as in scripts/package-mac.sh. Not for cargo: see there.
MIN_MACOS=13.4
# Without a target, swiftc builds for the macOS of this machine.
swiftc() { command swiftc -target "$(uname -m)-apple-macos$MIN_MACOS" "$@"; }
ROOT="$(cd "$(dirname "$0")" && pwd)"
cd "$ROOT/rs"
# Default = full build (voice + AI). Pass --portable for the lite variant, and
# --no-restart to leave the running clx alone.
FEATURES_FLAG="--features full"
RESTART=1
for option in "$@"; do
    case "$option" in
        --portable) FEATURES_FLAG="" ;;
        --no-restart) RESTART=0 ;;
        *) echo "[build] unknown option: $option" >&2; exit 2 ;;
    esac
done
cargo build -p capslockx-macos --release --bin capslockx $FEATURES_FLAG

# Each checkout is an app of its own to macOS. Sharing the release identifier
# would mix up their permissions, and System Settings ignores an app dragged
# into a list when another copy has the same identifier.
CHECKOUT="$(basename "$ROOT" | tr -c 'A-Za-z0-9\n' '-')"
DEV_ID="com.snomiao.capslockx.dev.$CHECKOUT"
DEV_NAME="CapsLockX Dev ($CHECKOUT)"

# The control client (`clx-do 'k c-c'`). It injects nothing itself, so it needs
# no permission and no stable signature.
cargo build -p clx-ipc --release --bin clx-do
cp target/release/clx-do "$ROOT/clx-do"

# Compile the Vision OCR helper into ./clx-ocr (Swift binary, no cargo involved).
# Needs Screen Recording permission at runtime to capture window pixels.
OCR_SRC="$ROOT/rs/adapters/macos/src/bin/clx-ocr.swift"
OCR_BIN="$ROOT/clx-ocr"
if [ -f "$OCR_SRC" ] && { [ ! -x "$OCR_BIN" ] || [ "$OCR_SRC" -nt "$OCR_BIN" ]; }; then
    swiftc -O -o "$OCR_BIN" "$OCR_SRC"
    "$ROOT/scripts/dev-sign.sh" "$OCR_BIN" "$DEV_ID.ocr"
    echo "[build] clx-ocr compiled + signed"
fi

# Only update the binary if the cargo output is newer than the signed clx.
# This preserves an ad hoc signature (and its Accessibility permission) across rebuilds
# that don't change the binary.
CARGO_BIN="target/release/capslockx"
CLX_BIN="$ROOT/clx"

if [ ! -f "$CLX_BIN" ] || ! cmp -s "$CARGO_BIN" "$CLX_BIN" 2>/dev/null; then
    # Binary changed — need to copy and re-codesign.
    # Into a new file, because a clx can be running from the old one (Apple: "Updating Mac
    # Software").
    cp "$CARGO_BIN" "$CLX_BIN.new"
    mv -f "$CLX_BIN.new" "$CLX_BIN"
    "$ROOT/scripts/dev-sign.sh" "$CLX_BIN" "$DEV_ID"
    echo "[build] done — clx signed (NEW binary)"
else
    echo "[build] done — binary unchanged, signature preserved"
fi

# ── Lightweight dev app bundle (Launch-at-Login branding) ───────────────────
# Wraps the already-signed dev `clx` binary in a minimal .app so System
# Settings → Privacy & Security → Accessibility shows it as "CapsLockX" with
# its icon, instead of a bare unbranded executable — macOS only reads
# Info.plist/icon branding for a process running from inside a real .app
# bundle. NOT the release bundle (see scripts/package-mac.sh for that): no
# path remapping, no zip/pkg, just a copy + static Info.plist, so it's cheap
# enough to refresh on every build.
DEV_APP="$ROOT/dist/CapsLockX-dev.app"
mkdir -p "$DEV_APP/Contents/MacOS" "$DEV_APP/Contents/Resources"

ICNS="$DEV_APP/Contents/Resources/CapsLockX.icns"
if [ ! -f "$ICNS" ]; then
    ICONSET="$ROOT/dist/.CapsLockX-dev.iconset"
    rm -rf "$ICONSET" && mkdir -p "$ICONSET"
    for s in 16 32 128 256 512; do
        sips -z "$s" "$s" "$ROOT/Data/XIconBlue.png" --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
    done
    cp "$ICONSET/icon_32x32.png"   "$ICONSET/icon_16x16@2x.png"
    cp "$ICONSET/icon_256x256.png" "$ICONSET/icon_128x128@2x.png"
    cp "$ICONSET/icon_512x512.png" "$ICONSET/icon_256x256@2x.png"
    iconutil -c icns "$ICONSET" -o "$ICNS"
    rm -rf "$ICONSET"
fi

cat > "$DEV_APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>$DEV_NAME</string>
    <key>CFBundleDisplayName</key><string>$DEV_NAME</string>
    <key>CFBundleIdentifier</key><string>$DEV_ID</string>
    <key>CFBundleExecutable</key><string>clx</string>
    <key>CFBundleIconFile</key><string>CapsLockX.icns</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <!-- Then macOS tells what other programs are called in the language of the user. -->
    <key>CFBundleAllowMixedLocalizations</key><true/>
    <key>LSMinimumSystemVersion</key><string>$MIN_MACOS</string>
    <key>LSUIElement</key><true/>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSMicrophoneUsageDescription</key><string>CapsLockX uses the microphone for push-to-talk voice input.</string>
</dict>
</plist>
PLIST

# Copy the built binary in, then codesign the WHOLE .app bundle. Signing the
# bundle (not just the inner Mach-O) is required so the Info.plist and
# Resources are sealed — otherwise `codesign --verify` reports "code has no
# resources but signature indicates they must be present" / "Info.plist not
# bound", TCC sees a broken app identity, and the Accessibility grant won't
# attach to the CapsLockX entry. The grant survives a rebuild only when signed
# with the certificate from scripts/setup-dev-signing.sh.
# New files again, for a clx that runs from this app.
rm -f "$DEV_APP/Contents/MacOS/clx" "$DEV_APP/Contents/MacOS/clx-do" "$DEV_APP/Contents/MacOS/clx-ocr"
cp "$CLX_BIN" "$DEV_APP/Contents/MacOS/clx"
cp "$ROOT/clx-do" "$DEV_APP/Contents/MacOS/clx-do"
# clx looks for the OCR helper beside itself.
[ -x "$OCR_BIN" ] && cp "$OCR_BIN" "$DEV_APP/Contents/MacOS/clx-ocr"
"$ROOT/scripts/dev-sign.sh" "$DEV_APP" "$DEV_ID"
if codesign --verify --strict "$DEV_APP" 2>/dev/null; then
    echo "[build] dev app bundle refreshed + signed: $DEV_APP"
else
    echo "[build] WARNING: dev app bundle signature failed to verify" >&2
fi

if [ "$RESTART" = 0 ]; then
    echo "[build] not restarted (--no-restart)"
    exit 0
fi

# Auto-restart: kill old instance, launch via wrapper.
pkill -f "CapsLockX/clx" 2>/dev/null || true
sleep 0.3
"$ROOT/bin/clx" &
echo "[build] clx restarted (pid $!)"
