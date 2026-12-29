#!/usr/bin/env bash
# the tests of live/, after ./build.sh. works from any folder.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

cd "$here"
node --test test/patch.test.mjs
(cd wasm && cargo build --release --example native)
node test/compare.mjs wasm/target/release/examples/native "$@"
