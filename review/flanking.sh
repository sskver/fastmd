#!/usr/bin/env bash
# What every code point is to the emphasis rules, fastmd against cmark. Run from the repo root.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
bin=$("$here/lib/build.sh" "$PWD" "$PWD/target")
exec nix shell nixpkgs#python3 nixpkgs#cmark -c python3 -I "$here/lib/flanking.py" cmark "$bin"
