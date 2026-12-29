#!/bin/bash
# Fail if a program or library in a folder needs something which another Mac may not
# have: only macOS itself and the files in this folder are allowed. Fail also if a file
# contains the folder of this repository or the login name in a path: packages get
# published, and nobody should see whose Mac has built them.
#
# Usage: scripts/check-mac-libs.sh <folder>
set -euo pipefail

bad=0
checked=0
while IFS= read -r -d '' file; do
    file -b "$file" | grep -q '^Mach-O' || continue
    checked=$((checked + 1))
    folder="$(cd "$(dirname "$file")" && pwd)"
    own="$(otool -D "$file" | sed -n 2p)"
    rpaths="$(otool -l "$file" | awk '/LC_RPATH/ {r=1} r && $1 == "path" {print $2; r=0}' |
        sed -e "s|@executable_path|$folder|" -e "s|@loader_path|$folder|")"
    # A library is found through the rpath of the program that loads it.
    case "$file" in *.dylib) rpaths="$folder" ;; esac
    while IFS= read -r lib; do
        case "$lib" in
            "$own" | /usr/lib/* | /System/*) continue ;;
            @rpath/*)
                found=0
                while IFS= read -r rpath; do
                    [ -n "$rpath" ] && [ -e "$rpath/${lib#@rpath/}" ] && found=1
                done <<<"$rpaths"
                [ "$found" = 1 ] && continue
                ;;
        esac
        echo "$file needs $lib" >&2
        bad=1
    done < <(otool -L "$file" | awk '/^\t/ {print $1}')
done < <(find "$1" -type f -print0)
[ "$checked" -gt 0 ] || { echo "no programs in $1" >&2; exit 1; }
me="$(id -un)"
while IFS= read -r file; do
    echo "$file contains a path of this Mac" >&2
    bad=1
done < <(LC_ALL=C grep -rlaF -e "$(cd "$(dirname "$0")/.." && pwd)" -e "$HOME" \
    -e "Users/$me/" -e "Users-$me-" -e "~$me/" "$1")
[ "$bad" = 0 ] && echo "$checked files need only macOS and each other"
exit "$bad"
