# A toolchain from `rustToolchain`: an official release, as a
# rust-toolchain.toml names it, cut into a slice for each derivation with
# only what that derivation uses.
{
  pkgs,
  lib,
  cargo-nix,
  source,
  prints,
  crossRunner,
  crossPkgs,
  hostTriple,
  crossTriple,
  ...
}: let
  table = {
    channel = "1.100.0";
    profile = "minimal";
    components = ["clippy" "llvm-tools"];
    targets = [crossTriple "wasm32-unknown-unknown"];
  };
  load = rustToolchain:
    cargo-nix.fromCargoLock {
      src = source;
      cargoNix = source + "/Cargo.nix";
      toolchain = {
        inherit pkgs rustToolchain;
        targets = {
          cross = {
            triple = crossTriple;
            pkgs = crossPkgs;
          };
          wasm.triple = "wasm32-unknown-unknown";
        };
      };
    };
  native = load table;
  # More components and targets than the build uses.
  wider = load (table
    // {
      components = table.components ++ ["rustfmt" "rust-analyzer" "rust-src"];
      targets = table.targets ++ ["riscv64gc-unknown-linux-gnu"];
    });
  fails = value: !(builtins.tryEval (builtins.seq value.drvPath true)).success;
in {
  facts = {
    # Components and targets the build does not use change none of its
    # derivations.
    unused-parts-change-nothing = (native.build {package = "app";}).drvPath == (wider.build {package = "app";}).drvPath;
    compiling-has-only-rustc-and-std = native.platform.rustc.tools == [] && native.platform.rustc.targets == [hostTriple];
    wasm-has-only-its-std = native.toolchain.wasm.platform.rustc.targets == ["wasm32-unknown-unknown"];
    clippy-adds-clippy = native.platform.clippy.tools == ["clippy"];
    docs-add-rustdoc = native.platform.rustdoc.tools == ["rustdoc"];
    # What the file does not list fails evaluation.
    clippy-needs-the-component = fails ((load (table // {components = ["llvm-tools"];})).clippy {workspace = true;});
    coverage-needs-the-component = fails (((load (table // {components = ["clippy"];})).extend {coverage = true;}).test {package = "app";}).coverage;
    target-needs-listing = fails ((load (table // {targets = ["wasm32-unknown-unknown"];})).toolchain.cross.build {package = "app";});
    bad-channel-fails = fails ((load (table // {channel = "not-a-channel";})).build {package = "app";});
    # A rustup channel picks its release from the manifests.
    minor-version-picks-latest-patch =
      lib.hasPrefix "1.99."
      (cargo-nix.rustToolchain {
        inherit pkgs;
        toolchain.channel = "1.99";
      }).version;
  };

  checks = {
    runs = prints "${native.build {package = "app";}}/bin/app" "42 ${hostTriple}";
    # Unit tests and doctests, which compile through the rustdoc slice.
    tests = native.test {workspace = true;};
    nextest = native.nextest {package = "app";};
    clippy = native.clippy {
      workspace = true;
      allTargets = true;
    };
    doc = pkgs.runCommand "doc" {} ''
      test -e ${native.doc {package = "app";}}/app/index.html
      touch $out
    '';
    coverage = pkgs.runCommand "coverage" {} ''
      grep -q '^SF:crates/app/src/lib.rs$' ${((native.extend {coverage = true;}).test {package = "app";}).coverage}/lcov.info
      touch $out
    '';
    wasm = pkgs.runCommand "wasm" {} ''
      test -s ${native.toolchain.wasm.build {package = "app";}}/bin/app.wasm
      touch $out
    '';
    no-toolchain-reference = pkgs.runCommand "no-toolchain-reference" {disallowedReferences = [native.platform.rustc];} ''
      mkdir $out
      cp ${native.build {package = "app";}}/bin/app $out/
    '';
  };

  crossChecks.runs = prints "${crossRunner} ${
    native.toolchain.cross.build {package = "app";}
  }/bin/app" "42 ${crossTriple}";
}
