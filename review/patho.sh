#!/usr/bin/env bash
# Pathological inputs: crash and growth scan. Run from the repo root.
# Env: PATHO_STRICT=1 (known-open items fail too), PATHO_TIMEOUT=30
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
bin=$("$here/lib/build.sh" "$PWD" "$PWD/target")
exec nix shell nixpkgs#python3 -c python3 -I "$here/lib/patho.py" "$bin"
