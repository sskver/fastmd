#!/usr/bin/env bash
# command line speed table: each corpus repeated 60 times through each
# tool's CLI, process start and I/O included, best of 5. run it pinned:
#   scripts/bench.sh scripts/cbench.sh
# tools come from nix: the shell needs cargo/rustc plus nixpkgs md4c, cmark
# and comrak; fastmd is release-built here if target/release/fastmd is stale
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
cd "$here"

[ -x target/release/fastmd ] || cargo build --release --quiet

reps=${CB_REPS:-60}
tries=${CB_TRIES:-5}

# build the repeated corpora once
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for name in spec readme posts; do
  src=corpus/spec-0.31.2.txt
  [ $name = readme ] && src=corpus/readme.md
  [ $name = posts ] && src=corpus/posts.md
  python3 -I -c "
import sys
data = open(sys.argv[1], 'rb').read()
open(sys.argv[2], 'wb').write(data * int(sys.argv[3]))" "$src" "$tmp/$name.md" "$reps"
done

timeit() { # tool file -> best-of-tries milliseconds with one decimal
  local tool=$1 file=$2 best=99999999 t0 t1
  for _ in $(seq "$tries"); do
    t0=$(date +%s%N)
    case $tool in
      fastmd)  target/release/fastmd <"$file" >/dev/null ;;
      md4c)    md2html <"$file" >/dev/null ;;
      cmark)   cmark --unsafe <"$file" >/dev/null ;;
      comrak)  comrak --unsafe --syntax-highlighting none <"$file" >/dev/null ;;
    esac
    t1=$(date +%s%N)
    ms=$(( (t1 - t0) / 100000 ))
    [ $ms -lt $best ] && best=$ms
  done
  printf '%d.%d' $((best / 10)) $((best % 10))
}

for name in spec readme posts; do
  size=$(wc -c <"$tmp/$name.md")
  printf '%s (%d KB)\t' "$name" $((size / 1024))
  for tool in fastmd md4c cmark comrak; do
    printf '%s: %sms\t' "$tool" "$(timeit "$tool" "$tmp/$name.md")"
  done
  printf '\n'
done
