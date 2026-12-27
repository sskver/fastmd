#!/usr/bin/env bash
# Differential fuzz of the GFM extensions vs cmark-gfm. Run from the repo root.
# Env: FUZZ_N=4000 FUZZ_MIN=5 GFM_EXT=table,tasklist
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
bin=$("$here/lib/build.sh" "$PWD" "$PWD/target")
exec nix shell nixpkgs#python3 nixpkgs#cmark-gfm nixpkgs#cmark -c python3 -I "$here/lib/fuzzgfm.py" "$bin"
