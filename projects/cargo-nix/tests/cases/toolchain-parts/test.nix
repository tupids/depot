# The parts of a toolchain that can be given: rustc, clippy, the linker and
# changed target cfg values.
{
  pkgs,
  lib,
  cargo-nix,
  source,
  workspace,
  prints,
  fails,
  crossRunner,
  crossPkgs,
  crossTriple,
  platformsOf,
  ...
}: let
  load = settings:
    cargo-nix.fromCargoLock {
      src = source;
      cargoNix = source + "/Cargo.nix";
      toolchain = {inherit pkgs;} // settings;
    };

  # A linker that leaves a mark: every binary it links carries this build id.
  marking = cc:
    pkgs.writeShellScript "marking-linker" ''
      exec ${cc}/bin/${cc.targetPrefix}cc -Wl,--build-id=0xcafecafecafecafecafecafecafecafecafecafe "$@"
    '';
  linker = marking pkgs.stdenv.cc;
  cross = crossPkgs;
  marked = binary:
    pkgs.runCommand "marked" {nativeBuildInputs = [pkgs.binutils];} ''
      readelf --notes ${binary} | grep -q "Build ID: cafecafecafecafecafecafecafecafecafecafe"
      touch $out
    '';

  # The host's cfg as a whole value, the table's with one more name.
  custom = load {
    host.cfg = let
      printed = cargo-nix.targets."x86_64-unknown-linux-gnu";
    in
      printed // {names = printed.names ++ ["custom_platform"];};
  };
in {
  facts = {
    "a command takes no toolchain" = fails (workspace.build {
      package = "app";
      toolchain = {inherit pkgs;};
    });
    "a target cannot set what it does not take" =
      fails
      (platformsOf {
        inherit pkgs;
        targets.arm = {
          triple = "aarch64-unknown-linux-gnu";
          inherit (pkgs) rustc;
        };
      }).targets.arm.triple;
    "a target needs a triple" =
      fails
      (platformsOf {
        inherit pkgs;
        targets.arm = {};
      }).targets.arm.triple;
    "no target can be called host" = fails (builtins.attrNames
      (platformsOf {
        inherit pkgs;
        targets.host.triple = "aarch64-unknown-linux-gnu";
      }).targets);
    "a target with the host's triple gets the host's package set" =
      (platformsOf {
        inherit pkgs;
        targets.same.triple = pkgs.stdenv.hostPlatform.rust.rustcTarget;
      }).targets.same.targetPkgs.hello.drvPath
      == pkgs.hello.drvPath;
    "a target with another triple gets no package set" =
      (platformsOf {
        inherit pkgs;
        targets.wasm.triple = "wasm32-unknown-unknown";
      }).targets.wasm.targetPkgs
      == null;
    "the host takes no triple" =
      fails
      (platformsOf {
        inherit pkgs;
        host.triple = "aarch64-unknown-linux-gnu";
      }).host.triple;
    "a workspace for a target stays on it through extend" =
      lib.elem crossTriple
      ((workspace.toolchain.cross.extend {pipelining = false;}).build {package = "app";}).bins.app.rustcArgs;
    "rustc's cfg leaves the custom dependency out" =
      !((load {}).crates {package = "app";}).transitive ? "custom-0.1.0";
    "a host cfg with an added name selects the custom dependency" = (custom.crates {package = "app";}).transitive ? "custom-0.1.0";
  };

  checks = {
    rustc = prints "${(load {inherit (pkgs) rustc;}).build {package = "app";}}/bin/app" "linked";
    clippy = (load {inherit (pkgs) clippy;}).clippy {workspace = true;};
    # Given only nixpkgs' rustc, clippy-driver still comes from nixpkgs.
    rustc-only-clippy = (load {inherit (pkgs) rustc;}).clippy {workspace = true;};
    rustc-and-clippy =
      (load {
        inherit (pkgs) rustc;
        inherit (pkgs) clippy;
      }).clippy
      {workspace = true;};

    linker = marked "${(load {host.linker = linker;}).build {package = "app";}}/bin/app";
  };

  # The same for a cross toolchain, around the other architecture's C compiler.
  # Build scripts and proc-macros keep the build machine's linker.
  crossChecks = let
    app =
      (load {
        targets.cross = {
          triple = cross.stdenv.hostPlatform.rust.rustcTarget;
          pkgs = cross;
          linker = marking cross.stdenv.cc;
        };
      }).toolchain.cross.build
      {package = "app";};
  in {
    linker = marked "${app}/bin/app";
    linker-runs = prints "${crossRunner} ${app}/bin/app" "linked";
  };
}
