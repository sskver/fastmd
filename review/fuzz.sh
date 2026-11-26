#!/usr/bin/env bash
# Differential fuzz vs cmark 0.31.2 --unsafe. Run from the repo root.
#   review/fuzz.sh              agreement per set for the working tree
#   review/fuzz.sh <commit|dir> also builds <commit> (git archive into a temp dir,
#                               own target dir) or the source tree <dir>, and lists
#                               inputs newly wrong vs it
# Env: FUZZ_N=4000 FUZZ_SETS=seed1-all,... FUZZ_MIN=3
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
head_bin=$("$here/lib/build.sh" "$PWD" "$PWD/target")
args=("$head_bin")
if [ $# -ge 1 ]; then
    if [ -d "$1" ]; then
        src=$(cd "$1" && pwd)
        args+=("$("$here/lib/build.sh" "$src" "$src/target")")
    else
        tmp=$(mktemp -d)
        trap 'rm -rf "$tmp"' EXIT
        git archive "$1" | tar -x -C "$tmp"
        args+=("$("$here/lib/build.sh" "$tmp" "$tmp/target")")
    fi
fi
nix shell nixpkgs#python3 nixpkgs#cmark -c python3 -I "$here/lib/fuzz.py" "${args[@]}"
