# std rebuilt from rust-src, as cargo's -Zbuild-std does: the whole of it
# for this machine, and only core and alloc for a board.
{
  pkgs,
  lib,
  cargo-nix,
  source,
  prints,
  fails,
  platformsOf,
  ...
}: let
  toolchain = {
    inherit pkgs;
    stdCargoNix = ./Cargo.rust-src.nix;
    host.buildStd = true;
    targets = {
      board = {
        triple = "thumbv7em-none-eabihf";
        buildStd.crates = ["core" "alloc"];
      };
      prebuilt = {
        triple = pkgs.stdenv.hostPlatform.rust.rustcTarget;
        inherit pkgs;
      };
    };
  };
  workspace = cargo-nix.fromCargoLock {
    src = source;
    cargoNix = source + "/Cargo.nix";
    inherit toolchain;
  };
  hello = workspace.build {
    package = "hello";
    profile = "abort";
  };
  usesSysroot = unit: lib.any (lib.hasInfix "sysroot") unit.rustcArgs;
in {
  facts = {
    "the host builds std when it asks to" = usesSysroot hello.bins.hello;
    "a target that does not ask keeps the prebuilt std" =
      !usesSysroot (workspace.toolchain.prebuilt.build {package = "hello";}).bins.hello;
    "building std needs stdCargoNix" =
      fails
      (platformsOf {
        inherit pkgs;
        host.buildStd = true;
      }).host.buildStd;
    "buildStd takes only crates and features" =
      fails
      (platformsOf {
        inherit pkgs;
        stdCargoNix = ./Cargo.rust-src.nix;
        host.buildStd.crate = ["core"];
      }).host.buildStd;
  };

  checks = {
    runs = prints "${hello}/bin/hello" "built with its own std";
    board = (workspace.toolchain.board.build {package = "firmware";}).lib;
  };

  # Generating Cargo.rust-src.nix reads rust-src, which is a build.
  ifdChecks.std-cargo-nix = workspace.stdCargoNixCheck;
}
