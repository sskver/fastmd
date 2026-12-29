#!/usr/bin/env bash
# serve web/ on http://127.0.0.1:8123. works from any folder.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

exec python3 -m http.server 8123 --bind 127.0.0.1 --directory "$here/web"
