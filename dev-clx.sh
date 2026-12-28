#!/bin/bash
# Auto-recompile and restart CLX core on code changes.
# Usage: ./dev-clx.sh
# The new clx ends the running one itself. bin/clx starts the binary of this checkout.
cd "$(dirname "$0")/rs"
export DYLD_LIBRARY_PATH="$(pwd)/target/release:${DYLD_LIBRARY_PATH}"

cargo watch \
  -w core/src \
  -w adapters/macos/src \
  -s '
    mkdir -p ../tmp
    cargo build -p capslockx-macos --release > ../tmp/dev-build.log 2>&1; failed=$?
    tail -5 ../tmp/dev-build.log
    [ $failed -eq 0 ] \
    && cp target/release/capslockx ../clx \
    && ../scripts/dev-sign.sh ../clx "com.snomiao.capslockx.dev.$(basename "$(dirname "$PWD")")" \
    && echo "[dev] restarting CLX..." \
    && CLX_REBUILDING=1 ../bin/clx &
  '
