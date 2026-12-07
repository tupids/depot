# One toolchain bundle given as `rustc`: rustc, clippy-driver, rustdoc and
# std for several targets in one package. The bundle is the `full` slice of
# an official release, which is laid out like rustup's.
{
  pkgs,
  cargo-nix,
  source,
  prints,
  crossRunner,
  crossPkgs,
  hostTriple,
  crossTriple,
  ...
}: let
  releaseWith = components:
    cargo-nix.rustToolchain {
      inherit pkgs;
      toolchain = {
        channel = "1.100.0";
        profile = "minimal";
        inherit components;
        targets = [
          crossTriple
          "wasm32-unknown-unknown"
        ];
      };
    };
  # llvm-profdata and llvm-cov for coverage, from the bundle's own LLVM.
  # rust-src puts std's source in the sysroot, where rustc finds it.
  rust = (releaseWith ["clippy" "llvm-tools" "rust-src"]).full;
  load = toolchain:
    cargo-nix.fromCargoLock {
      src = source;
      cargoNix = source + "/Cargo.nix";
      inherit toolchain;
    };
  # One bundle for every target.
  native = load {
    inherit pkgs;
    rustc = rust;
    targets = {
      cross = {
        triple = crossTriple;
        pkgs = crossPkgs;
      };
      # No package set: the bundle links wasm with its own rust-lld.
      wasm.triple = "wasm32-unknown-unknown";
    };
  };
in {
  checks = {
    runs = prints "${native.build {package = "app";}}/bin/app" "42 ${hostTriple}";
    tests = native.test {workspace = true;};
    # std's paths in the binary are /rustc/<commit>, as in official builds.
    no-toolchain-reference = pkgs.runCommand "no-toolchain-reference" {disallowedReferences = [rust];} ''
      mkdir $out
      cp ${native.build {package = "app";}}/bin/app $out/
    '';
    # Without the component, the report says what to add.
    coverage-needs-llvm-tools = let
      plain = load {
        inherit pkgs;
        rustc = (releaseWith ["clippy"]).full;
      };
      failure = pkgs.testers.testBuildFailure ((plain.extend {coverage = true;}).test {package = "app";}).coverage;
    in
      pkgs.runCommand "coverage-needs-llvm-tools" {} ''
        grep -q "add the \`llvm-tools\` component" ${failure}/testBuildFailure.log
        touch $out
      '';

    coverage = pkgs.runCommand "coverage" {} ''
      grep -q '^SF:crates/app/src/lib.rs$' ${((native.extend {coverage = true;}).test {package = "app";}).coverage}/lcov.info
      touch $out
    '';
    nextest = native.nextest {package = "app";};
    clippy = native.clippy {
      workspace = true;
      allTargets = true;
    };
    doc = pkgs.runCommand "doc" {} ''
      test -e ${native.doc {package = "app";}}/app/index.html
      touch $out
    '';
    wasm = pkgs.runCommand "wasm" {} ''
      test -s ${native.toolchain.wasm.build {package = "app";}}/bin/app.wasm
      touch $out
    '';
  };

  # The bundle's std for the other architecture, and the same rustc for the
  # build script and the proc-macro on this machine.
  crossChecks.runs = prints "${crossRunner} ${
    native.toolchain.cross.build {package = "app";}
  }/bin/app" "42 ${crossTriple}";
}
