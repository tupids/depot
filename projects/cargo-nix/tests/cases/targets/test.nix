# Which cargo targets a call selects, one kind of target at a time.
{
  lib,
  workspace,
  prints,
  fails,
  ...
}: let
  build = arguments: workspace.build ({package = "app";} // arguments);
  test = arguments: workspace.test ({package = "app";} // arguments);
  testBinaries = build {tests = true;};
in {
  facts = {
    "meta comes from Cargo.toml" = let
      inherit ((workspace.build {package = "app";})) meta;
    in
      meta.description
      == "Selects targets the way cargo does"
      && meta.homepage == "https://example.com/app"
      && map (license: license.spdxId) meta.license == ["MIT" "Apache-2.0"];
    "a given meta field wins over Cargo.toml" =
      (workspace.build {
        package = "app";
        meta.description = "mine";
      }).meta.description
      == "mine";
    "several binaries and no default-run pick no main program, as with cargo run" =
      !((workspace.build {package = "app";}).meta ? mainProgram);
    "the only binary built is the main program" =
      (workspace.build {
        package = "app";
        bins = ["extra"];
      }).meta.mainProgram
      == "extra";
    "a given main program wins" =
      (workspace.build {
        package = "app";
        meta.mainProgram = "gated";
      }).meta.mainProgram
      == "gated";
    "other meta keeps the main program" =
      (workspace.build {
        package = "app";
        bins = ["extra"];
        meta.description = "only extra";
      }).meta.mainProgram
      == "extra";
    "a bin is the same derivation whatever else is selected" =
      (build {}).bins.extra.drvPath == (build {bins = ["extra"];}).bins.extra.drvPath;

    "tests = true compiles the test kinds and no plain bins" = lib.attrNames testBinaries.bins == [];

    "tests = true compiles the integration tests" = lib.attrNames testBinaries.tests == ["api"];

    "tests = true compiles the bins as tests" =
      lib.attrNames testBinaries.binTests
      == [
        "app"
        "extra"
      ];

    "lib = true tests only the lib" = let
      only = test {lib = true;};
    in
      only.libTest != null && only.binTests == {} && only.tests == {};

    "test runs the executables build compiles" =
      (test {}).tests.api.executable.drvPath == testBinaries.tests.api.drvPath;

    "a bin whose required features are off is skipped" = !((build {}).bins ? gated);

    "a bin whose required features are off cannot be named" = fails (build {bins = ["gated"];});

    "a bin whose required features are on is built" = (build {features = ["gate"];}).bins ? gated;

    "an unknown bin is refused" = fails (build {bins = ["nope"];});

    "the singular bin is refused, since bins takes names" = fails (build {bin = ["extra"];});

    "lib takes only true or false" = fails (build {lib = ["app"];});

    "check stops at metadata" = builtins.elem "--emit=metadata" (workspace.check {package = "app";}).lib.rustcArgs;
    "check links nothing" = builtins.elem "--emit=metadata" (workspace.check {package = "app";}).bins.app.rustcArgs;
  };

  checks = {
    bins = prints "ls ${build {bins = ["extra"];}}/bin" "extra";
    test-binaries = prints "ls ${testBinaries}/tests" "api\nbin-app\nbin-extra\nlib-app";
    tests = test {};
    # Benches and examples are compiled as tests and run, as with
    # `cargo test --all-targets`.
    all-targets = test {allTargets = true;};
    check = workspace.check {
      package = "app";
      allTargets = true;
    };
  };

  mainPackage = "app";

  # Targets, compared with the roots of cargo's unit graph.
  selection = [
    "build"
    "build --lib"
    "build --bins"
    "build --bin extra"
    "build --bin extra --bin app"
    "build --tests"
    "build --test api"
    "build --benches"
    "build --bench speed"
    "build --examples"
    "build --example demo"
    "build --all-targets"
    "build --lib --tests"
    "build --features gate"
    "build --bin gated --features gate"
    "test"
    "test --lib"
    "test --bins"
    "test --bin extra"
    "test --tests"
    "test --test api"
    "test --benches"
    "test --examples"
    "test --example demo"
    "test --bench speed"
    "test --all-targets"
    "check"
    "check --lib"
    "check --tests"
    "check --all-targets"
    "bench"
    "bench --bench speed"
    "bench --lib"
  ];
}
