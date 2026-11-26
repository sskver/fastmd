#!/usr/bin/env bash
# build.sh <source-dir> <target-dir>: release-build the fastmd CLI, print its path
set -euo pipefail
src=$1; tgt=$2
( cd "$src" && CARGO_TARGET_DIR="$tgt" nix shell nixpkgs#cargo nixpkgs#rustc nixpkgs#gcc \
    -c cargo build --release --quiet --bin fastmd ) >&2
echo "$tgt/release/fastmd"
