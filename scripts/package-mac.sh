#!/bin/bash
# Build a self-contained, signed CapsLockX.app and release artifacts (.pkg + .zip).
#
# The bundle is relocatable: helper binaries and skills travel inside it, and the
# tray icon is compiled into the binary. The result can be dropped in
# /Applications, installed via the .pkg, or unzipped anywhere.
#
# otoji, which does the speech recognition, is not in it: clx offers to install it
# when the user wants to speak (rs/core/src/modules/voice_setup.rs).
#
# Usage:
#   scripts/package-mac.sh              # full build (voice + AI) then package
#   scripts/package-mac.sh --no-build   # package whatever is already in target/release
#   scripts/package-mac.sh --terminal   # only the .dmg and the .tar.gz for the terminal
#
# Output (dist/):
#   CapsLockX.app                       signed app bundle
#   CapsLockX-<ver>-macos-arm64.zip     ditto archive (preserves signature)
#   CapsLockX-<ver>-macos-arm64.pkg     installer (drops the app in /Applications)
# With --terminal (dist/), a bare `clx` and `clx-do` instead of an app:
#   CapsLockX-setup-macos-arm64.dmg         with voice input and AI
#   CapsLockX-portable-macos-arm64.tar.gz   without them
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

VERSION="$(grep -m1 '"version"' package.json | sed -E 's/.*"version": *"([^"]+)".*/\1/')"
ARCH="$(uname -m)"
APP_ID="com.snomiao.capslockx"
APP_NAME="CapsLockX"
# Dedicated target dir: the path-remapped RUSTFLAGS below differ from the dev
# build, so isolating here keeps `build.sh`'s incremental cache warm.
export CARGO_TARGET_DIR="$ROOT/rs/target/dist"
TARGET="$CARGO_TARGET_DIR/release"
# The oldest macOS that the app supports. build.sh has the same number. Do not pass it to
# cargo as MACOSX_DEPLOYMENT_TARGET: from 12.0 on the linker binds every function at
# start, and clx would then need macOS 14.2 for the audio tap (audio_tap.rs).
MIN_MACOS=13.4
DIST="$ROOT/dist"
APP="$DIST/$APP_NAME.app"

NO_BUILD=0
TERMINAL=0
case "${1:-}" in
    "") ;;
    --no-build) NO_BUILD=1 ;;
    --terminal) TERMINAL=1 ;;
    *) echo "unknown option: $1" >&2; exit 1 ;;
esac

# ── 1. Build release binaries (voice + AI) ───────────────────────────────────
# Remap absolute build paths so the PUBLIC release binaries don't leak the
# builder's username / home layout. Rust bakes dependency source paths into
# panic metadata (e.g. /Users/<you>/.cargo/registry/...); these rules strip the
# real home and repo prefixes. Changing RUSTFLAGS forces a full recompile.
CARGO_HOME_DIR="${CARGO_HOME:-$HOME/.cargo}"
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$CARGO_HOME_DIR=cargo --remap-path-prefix=$ROOT=. --remap-path-prefix=$HOME=home"
# --remap-path-prefix is a rustc flag; native -sys crates (whisper.cpp, etc.)
# are built by cc-rs and need the clang equivalent or they leak the build path.
# Without the last flag they are compiled for the macOS of the SDK, not for the oldest one.
C_FLAGS="-ffile-prefix-map=$ROOT=. -ffile-prefix-map=$HOME=home -mmacosx-version-min=$MIN_MACOS"
export CFLAGS="${CFLAGS:-} $C_FLAGS"
export CXXFLAGS="${CXXFLAGS:-} $C_FLAGS"
if [ "$NO_BUILD" -eq 0 ]; then
    echo "[pkg] building release binaries (--features full, path-remapped)…"
    ( cd rs && cargo build -p capslockx-macos --release --features full \
        --bin capslockx --bin clx-agent --bin clx-prompt --bin clx-media )
    ( cd rs && cargo build -p clx-ipc --release --bin clx-do )
fi

# Vision OCR helper (Swift). Rebuild if source is newer. Do not take the one that build.sh
# leaves in $ROOT: it can be made for the macOS of this machine.
OCR_SRC="$ROOT/rs/adapters/macos/src/bin/clx-ocr.swift"
OCR_BIN="$TARGET/clx-ocr"
if [ -f "$OCR_SRC" ] && { [ ! -x "$OCR_BIN" ] || [ "$OCR_SRC" -nt "$OCR_BIN" ]; }; then
    echo "[pkg] compiling clx-ocr…"
    swiftc -O -target "$ARCH-apple-macos$MIN_MACOS" -o "$OCR_BIN" "$OCR_SRC"
fi

# Copy a program into a package, without the paths of this Mac that are still in it: the
# bundled OpenSSL keeps its build folder and the flags from above as text. The new text has
# the same length, or the program would break. It breaks the signature, so sign afterwards.
copy_program() { # <program> <copy>
    local path
    cp "$1" "$2"
    for path in "$ROOT" "$CARGO_HOME_DIR" "$HOME"; do
        LOCAL_PATH="$path" perl -0777 -pi -e \
            's|\Q$ENV{LOCAL_PATH}\E|"/" . "x" x (length($ENV{LOCAL_PATH}) - 1)|ge' "$2"
    done
}

# clx-do is what scripts and agents call, so a package without a working one is broken.
add_clx_do() { # <folder with clx>
    copy_program "$TARGET/clx-do" "$1/clx-do"
    codesign -s - --force --timestamp=none --identifier "$APP_ID.clx-do" "$1/clx-do"
    [ "$("$1/clx-do" --version)" = "clx-do $VERSION" ]
}

# ── The two packages for the terminal ────────────────────────────────────────
if [ "$TERMINAL" -eq 1 ]; then
    STAGE="$(mktemp -d)"
    trap 'rm -rf "$STAGE"' EXIT
    mkdir -p "$DIST"

    echo "[pkg] building the .dmg…"
    DIR="$STAGE/dmg"
    mkdir "$DIR"
    copy_program "$TARGET/capslockx" "$DIR/clx"
    copy_program "$OCR_BIN" "$DIR/clx-ocr"
    add_clx_do "$DIR"
    git archive HEAD:scripts install.sh | tar -xf - -C "$DIR"
    codesign -s - --force --identifier "$APP_ID" "$DIR/clx"
    codesign -s - --force --identifier "$APP_ID.ocr" "$DIR/clx-ocr"
    scripts/check-mac-libs.sh "$DIR"
    # Without -fs it is APFS as the building macOS writes it. Every macOS can read HFS+.
    hdiutil create -quiet -ov -fs HFS+ -format UDZO -volname "$APP_NAME $VERSION" \
        -srcfolder "$DIR" "$DIST/$APP_NAME-setup-macos-$ARCH.dmg"

    # Last, because it replaces the full program in the target folder.
    echo "[pkg] building the .tar.gz…"
    ( cd rs && cargo build -p capslockx-macos --release --bin capslockx )
    NAME="$APP_NAME-portable-macos-$ARCH"
    DIR="$STAGE/$NAME"
    mkdir "$DIR"
    copy_program "$TARGET/capslockx" "$DIR/clx"
    copy_program "$OCR_BIN" "$DIR/clx-ocr"
    add_clx_do "$DIR"
    git archive HEAD:scripts install.sh | tar -xf - -C "$DIR"
    codesign -s - --force --identifier "$APP_ID" "$DIR/clx"
    codesign -s - --force --identifier "$APP_ID.ocr" "$DIR/clx-ocr"
    scripts/check-mac-libs.sh "$DIR"
    tar --uid 0 --gid 0 --uname root --gname wheel -czf "$DIST/$NAME.tar.gz" -C "$STAGE" "$NAME"
    exit 0
fi

# ── 2. Generate CapsLockX.icns from the brand icon ───────────────────────────
echo "[pkg] generating icon…"
ICON_SRC="$ROOT/Data/XIconBlue.png"
ICONSET="$DIST/CapsLockX.iconset"
rm -rf "$ICONSET" && mkdir -p "$ICONSET"
for s in 16 32 64 128 256 512 1024; do
    sips -z "$s" "$s" "$ICON_SRC" --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
done
# Retina (@2x) variants reuse the next size up.
cp "$ICONSET/icon_32x32.png"     "$ICONSET/icon_16x16@2x.png"
cp "$ICONSET/icon_64x64.png"     "$ICONSET/icon_32x32@2x.png"
cp "$ICONSET/icon_256x256.png"   "$ICONSET/icon_128x128@2x.png"
cp "$ICONSET/icon_512x512.png"   "$ICONSET/icon_256x256@2x.png"
cp "$ICONSET/icon_1024x1024.png" "$ICONSET/icon_512x512@2x.png"
rm -f "$ICONSET/icon_64x64.png" "$ICONSET/icon_1024x1024.png"  # not valid iconset names

# ── 3. Assemble the bundle ───────────────────────────────────────────────────
echo "[pkg] assembling $APP_NAME.app…"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources" "$APP/Contents/skills"

iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/CapsLockX.icns"

# Main binary is named `clx` so the daemon's `pgrep -x clx` dedup keeps working.
copy_program "$TARGET/capslockx" "$APP/Contents/MacOS/clx"
for b in clx-agent clx-prompt clx-media; do
    [ -x "$TARGET/$b" ] && copy_program "$TARGET/$b" "$APP/Contents/MacOS/$b"
done
[ -x "$OCR_BIN" ] && copy_program "$OCR_BIN" "$APP/Contents/MacOS/clx-ocr"
add_clx_do "$APP/Contents/MacOS"

# Skills (agent system prompt) — read-only, resolved via ../skills from the exe. Taken from
# the last commit: an editor or the Finder may have left something private in the folder.
git archive HEAD skills | tar -xf - -C "$APP/Contents"

# ── 4. Does it start on another Mac? ─────────────────────────────────────────
CLX="$APP/Contents/MacOS/clx"
"$ROOT/scripts/check-mac-libs.sh" "$APP/Contents"

# ── 5. Info.plist ────────────────────────────────────────────────────────────
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>$APP_NAME</string>
    <key>CFBundleDisplayName</key><string>$APP_NAME</string>
    <key>CFBundleIdentifier</key><string>$APP_ID</string>
    <key>CFBundleVersion</key><string>$VERSION</string>
    <key>CFBundleShortVersionString</key><string>$VERSION</string>
    <key>CFBundleExecutable</key><string>clx</string>
    <key>CFBundleIconFile</key><string>CapsLockX.icns</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>LSMinimumSystemVersion</key><string>$MIN_MACOS</string>
    <key>LSUIElement</key><true/>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSMicrophoneUsageDescription</key><string>CapsLockX uses the microphone for push-to-talk voice input.</string>
    <key>NSAppleEventsUsageDescription</key><string>CapsLockX uses Apple Events to read the accessibility tree for its agent.</string>
</dict>
</plist>
PLIST

# ── 6. Codesign inside-out (stable identifier ⇒ permissions persist) ─────────
echo "[pkg] codesigning…"
for b in clx-agent clx-prompt clx-media clx-ocr; do
    [ -e "$APP/Contents/MacOS/$b" ] && \
        codesign -s - --force --timestamp=none --identifier "$APP_ID.$b" "$APP/Contents/MacOS/$b"
done
# The main binary keeps the historical identifier, but that alone does not keep the
# permissions. The signature is ad hoc, so macOS ties Accessibility and Screen
# Recording to this exact file, and users must grant both again after an update.
# Not with the hardened runtime: macOS would then refuse otoji the microphone, which it
# asks for on behalf of this app.
codesign -s - --force --timestamp=none --identifier "$APP_ID" "$APP"
codesign --verify --deep --strict "$APP" && echo "[pkg] signature OK"

# ── 7. Package: zip + pkg ────────────────────────────────────────────────────
BASE="$APP_NAME-$VERSION-macos-$ARCH"
echo "[pkg] zipping…"
rm -f "$DIST/$BASE.zip"
# Only the files: access lists can name the user, and the times would show the time zone.
TZ=UTC ditto -c -k --norsrc --noextattr --noqtn --noacl --keepParent "$APP" "$DIST/$BASE.zip"

echo "[pkg] building installer .pkg…"
pkgbuild --install-location /Applications \
    --component "$APP" \
    --identifier "$APP_ID" \
    --version "$VERSION" \
    "$DIST/$BASE.pkg" >/dev/null
# pkgbuild notes the name of the user. Pack the same files again without it.
PKG_FILES="$DIST/pkg"
rm -rf "$PKG_FILES"
pkgutil --expand "$DIST/$BASE.pkg" "$PKG_FILES"
rm "$DIST/$BASE.pkg"
( cd "$PKG_FILES" && xar --compression none --distribution -cf "$DIST/$BASE.pkg" ./* )

# Cleanup intermediates.
rm -rf "$ICONSET" "$PKG_FILES"

echo
echo "[pkg] done — artifacts in dist/:"
ls -lh "$DIST" | grep -E "$BASE|$APP_NAME.app" | awk '{print "  "$9"  "$5}'
echo
echo "  Upload to GitHub release with:"
echo "    gh release create v$VERSION dist/$BASE.zip dist/$BASE.pkg --title \"$APP_NAME v$VERSION\""
