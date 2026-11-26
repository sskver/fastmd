#!/usr/bin/env bash
# Golden regression cases (review/cases.json). Run from the repo root.
# Exit 0 = every 'match' and 'accepted' case passes; known-open cases are XFAIL.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
bin=$("$here/lib/build.sh" "$PWD" "$PWD/target")
exec nix shell nixpkgs#python3 -c python3 -I "$here/lib/run_cases.py" "$bin" "$here/cases.json"
