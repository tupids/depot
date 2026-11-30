# The generator, built by the library from the Cargo.nix it wrote for itself.
{
  toolchain,
  cargo-nix,
}: let
  inherit (toolchain.pkgs) lib;

  cargo = cargo-nix.fromCargoLock {
    src = ./.;
    cargoNix = ./Cargo.nix;
    inherit toolchain;
    # Only what the crate is compiled from. Editing this file or Cargo.nix
    # then rebuilds nothing.
    crates.cargo-nix.src = lib.fileset.toSource {
      root = ./.;
      fileset = lib.fileset.unions [
        ./Cargo.toml
        ./src
        ./shared
      ];
    };
  };
in {
  package = cargo.build {};

  clippy = cargo.clippy {allTargets = true;};

  tests = cargo.nextest {junit = true;};

  doc = cargo.doc {noDeps = true;};

  is-current = cargo.cargoNixCheck;
}
