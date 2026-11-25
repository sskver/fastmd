#!/usr/bin/env bash
# Profile-guided build. Needs llvm-profdata matching rustc's LLVM version
# (rustc --version --verbose); e.g. nix shell nixpkgs#llvmPackages_23.llvm.
# Usage: scripts/pgo.sh [bench|build|...]   (default: bench)
set -euo pipefail
PGO=${PGO:-/tmp/fastmd-pgo}
rm -rf "$PGO" && mkdir -p "$PGO"
RUSTFLAGS="-Cprofile-generate=$PGO" cargo build --release --quiet
for _ in $(seq 1 "${REPS:-30}"); do
  for f in corpus/spec-0.31.2.txt corpus/posts.md corpus/readme.md; do
    ./target/release/fastmd "$f" >/dev/null
  done
done
llvm-profdata merge -o "$PGO/all.profdata" "$PGO"/*.profraw
exec env RUSTFLAGS="-Cprofile-use=$PGO/all.profdata -Cprofile-error-report=warn" \
  cargo "${@:-bench}"
