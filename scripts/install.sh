#!/bin/bash
# CapsLockX installer for macOS and Linux
# Usage: curl -fsSL https://raw.githubusercontent.com/snolab/CapsLockX/beta/scripts/install.sh | bash
set -euo pipefail

REPO="snolab/CapsLockX"
BIN="/usr/local/bin/clx"
APP="/Applications/CapsLockX.app"

OS="$(uname -s)"
ARCH="$(uname -m)"
case "${OS}-${ARCH}" in
    Darwin-arm64 | Darwin-x86_64) FILE="-macos-${ARCH}\.zip" ;;
    Linux-x86_64) FILE="-portable-linux-x86_64\.tar\.gz" ;;
    *) echo "Unsupported platform: ${OS}-${ARCH}" >&2; exit 1 ;;
esac

# The packages of a release arrive one by one, so take the newest release that has
# the file for this system. Releases come newest first.
if [ -n "${CLX_VERSION:-}" ]; then
    RELEASES="releases/tags/${CLX_VERSION}"
else
    RELEASES="releases?per_page=20"
fi
JSON="$(curl -fsSL "https://api.github.com/repos/${REPO}/${RELEASES}")"
URL="$(grep -oE "https://github\.com/[^\"]*/download/[^\"]*${FILE}\"" <<<"$JSON" | sed -n '1s/"$//p')" || true
if [ -z "$URL" ]; then
    echo "No CapsLockX package for ${OS} ${ARCH} in ${CLX_VERSION:-the latest releases}" >&2
    exit 1
fi
echo "Installing ${URL##*/download/}..."

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
curl -fL --progress-bar -o "$TMP/package" "$URL"

as_owner() { # <folder> <command...>: with sudo only where it is needed
    if [ -w "$1" ]; then "${@:2}"; else sudo "${@:2}"; fi
}
[ -d "${BIN%/*}" ] || sudo mkdir -p "${BIN%/*}"

if [ "$OS" = "Darwin" ]; then
    ditto -x -k "$TMP/package" "$TMP/new"
    as_owner "${APP%/*}" rm -rf "$APP"
    as_owner "${APP%/*}" mv "$TMP/new/CapsLockX.app" "$APP"
    # Not a link: clx finds its libraries and helpers from its own place in the app.
    printf '#!/bin/bash\nexec "%s/Contents/MacOS/clx" "$@"\n' "$APP" >"$TMP/clx"
    ln -s "$APP/Contents/MacOS/clx-do" "$TMP/clx-do"
else
    tar xzf "$TMP/package" -C "$TMP" --strip-components=1
fi
chmod 755 "$TMP/clx"
for program in clx clx-do; do
    # Also if the new release has none: an old one would not fit it.
    as_owner "${BIN%/*}" rm -f "${BIN%/*}/$program"
    # Releases up to 2.2.0-beta.8 have no clx-do for this system.
    [ -e "$TMP/$program" ] || [ -L "$TMP/$program" ] || continue
    as_owner "${BIN%/*}" mv "$TMP/$program" "${BIN%/*}/$program"
done

echo "Installed ${BIN}. Run 'clx' to start CapsLockX."
if [ "$OS" = "Darwin" ]; then
    echo "Then allow CapsLockX in System Settings → Privacy & Security → Accessibility."
else
    echo "clx needs access to input devices, see docs/installation.md."
fi
