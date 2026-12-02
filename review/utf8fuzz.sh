#!/usr/bin/env bash
# Tab and non-ASCII fuzz: valid UTF-8 output, no crash. Run from the repo root.
# Env: FUZZ_N=15000 FUZZ_SEEDS=99,100
#      DEBUG=1 builds a debug binary, so the debug assertions on block line ranges are active
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
if [ "${DEBUG:-}" = 1 ]; then
    nix shell nixpkgs#cargo nixpkgs#rustc nixpkgs#gcc -c cargo build --quiet --bin fastmd >&2
    bin=$PWD/target/debug/fastmd
else
    bin=$("$here/lib/build.sh" "$PWD" "$PWD/target")
fi
exec nix shell nixpkgs#python3 -c python3 -I "$here/lib/utf8fuzz.py" "$bin"
