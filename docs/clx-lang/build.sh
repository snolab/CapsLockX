#!/bin/sh
# Builds clx-do.wasm, the interpreter of clx-do for the manual, and says from which
# source it is. Run it after a change in rs/ipc/src, and commit the result.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
cd "$here/../../rs"
target=${CARGO_TARGET_DIR:-target}
# No path of this computer in what is published.
RUSTFLAGS="--remap-path-prefix=$HOME=/home --remap-path-prefix=$(pwd)=/rs" \
CARGO_PROFILE_RELEASE_OPT_LEVEL=s CARGO_PROFILE_RELEASE_STRIP=true \
  cargo rustc -p clx-ipc --lib --crate-type cdylib --release --target wasm32-unknown-unknown
cp "$target/wasm32-unknown-unknown/release/clx_ipc.wasm" "$here/clx-do.wasm"
node "$here/check.cjs" --stamp
