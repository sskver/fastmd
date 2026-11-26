# Development shell for fastmd.
#
# The rustup toolchain's linker wrapper is fragile on this machine (its
# ld.lld shim can point at a GC'd nix store path), so the plain nixpkgs
# compiler stack is used directly. cargo test / cargo bench work from
# this shell.
with import <nixpkgs> {};
mkShell {
  packages = [ cargo rustc gcc pkg-config ];
}
