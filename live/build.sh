#!/usr/bin/env bash
# build the wasm crate and copy it to web/fastmd.wasm. works from any folder.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

cd "$here/wasm"
# keep the paths of this machine out of the wasm file, it is public. simd128 is in every
# browser since 2023, and wasm cannot test for it at run time
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=~ --remap-path-prefix=$(dirname "$here")=fastmd -C target-feature=+simd128"
cargo build --release --target wasm32-unknown-unknown

wasm-opt -O3 --enable-simd --enable-bulk-memory --enable-sign-ext --enable-mutable-globals \
  --enable-nontrapping-float-to-int --enable-reference-types --enable-multivalue \
  target/wasm32-unknown-unknown/release/fastmd_live.wasm -o "$here/web/fastmd.wasm"
echo "built web/fastmd.wasm"
