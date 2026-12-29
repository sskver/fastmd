{
  description = "fastmd - a fast CommonMark to HTML renderer in rust";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-utils.url = "github:numtide/flake-utils";
  };

  outputs = { self, nixpkgs, flake-utils }:
    flake-utils.lib.eachDefaultSystem (system:
      let
        pkgs = import nixpkgs { inherit system; };
      in
      {
        packages.default = pkgs.rustPlatform.buildRustPackage {
          pname = "fastmd";
          # one source of truth: the release bot bumps Cargo.toml
          version = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).package.version;
          src = ./.;
          cargoLock.lockFile = ./Cargo.lock;

          # the test suite includes wall-clock scaling guards, which are not
          # meaningful inside the build sandbox: run `cargo test --release`
          # from the dev shell instead
          doCheck = false;

          meta.mainProgram = "fastmd";
        };

        # the plain nixpkgs compiler stack on purpose: the rustup toolchain's
        # linker wrapper can point at a garbage-collected store path
        devShells.default = pkgs.mkShell {
          buildInputs = with pkgs; [
            cargo
            rustc
            clippy
            rustfmt
            gcc
            pkg-config
            # review kit: differential checks against the reference renderer
            cmark
            python3
          ];

          shellHook = ''
            echo "fastmd dev shell: $(rustc --version | cut -d' ' -f1-2), cmark $(cmark --version | head -n1 | cut -d' ' -f2)"
          '';
        };

        # `nix develop .#live`: the wasm build of live/ and its tests
        devShells.live = pkgs.mkShell {
          packages = with pkgs; [ cargo rustc clippy gcc lld binaryen nodejs python3 ];
        };
      });
}
