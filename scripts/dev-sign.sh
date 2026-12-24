#!/bin/bash
# Sign a development build: scripts/dev-sign.sh <path> <identifier>
# With the certificate from setup-dev-signing.sh if there is one, else ad hoc.
set -euo pipefail
CERT="$(security find-certificate -c "${CLX_SIGN_IDENTITY:-CapsLockX Dev}" -Z 2>/dev/null | awk '/^SHA-1/ {print $NF; exit}' || true)"
if [ -n "$CERT" ] && codesign -s "$CERT" --force --identifier "$2" "$1"; then
    exit 0
fi
echo "[sign] ad hoc: macOS will ask for permissions again after a rebuild (see scripts/setup-dev-signing.sh)" >&2
codesign -s - --force --identifier "$2" "$1"
