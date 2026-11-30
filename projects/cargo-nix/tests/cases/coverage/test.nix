# Coverage: a workspace with `coverage` compiles its members instrumented,
# and a test result's `.coverage` merges the profiles the runs wrote into
# lcov.info.
{
  pkgs,
  lib,
  workspace,
  fails,
  ...
}: let
  # Function records name the mangled symbol, which holds `3app<len><name>`.
  covered = report:
    pkgs.runCommand "covered" {} ''
      lcov=${report}/lcov.info
      grep -q '^SF:src/lib.rs$' $lcov
      ! grep -q '^SF:/' $lcov
      ! grep -q '^SF:itoa' $lcov
      ! grep -q '^SF:<anon>' $lcov
      grep -Eq '^FNDA:[1-9][0-9]*,.*3app3hit' $lcov
      grep -Eq '^FNDA:[1-9][0-9]*,.*3app10integrated' $lcov
      grep -Eq '^FNDA:[1-9][0-9]*,.*3app10documented' $lcov
      grep -Eq '^FNDA:0,.*3app6missed' $lcov
      ! grep -q '3app8excluded' $lcov
      touch $out
    '';

  # Coverage is a setting of the workspace, for every command.
  covering = workspace.extend {coverage = true;};
  lcovOf = workspace: arguments: "${(workspace.test ({package = "app";} // arguments)).coverage}/lcov.info";
  crates = coverage: ((
    if coverage
    then covering
    else workspace
  ).crates {package = "app";});
  instrumented = unit: lib.elem "instrument-coverage" unit.rustcArgs;
in {
  facts = {
    "a member is compiled instrumented" = instrumented (crates true).lib;
    "a dependency is not" = !instrumented (crates true).transitive."itoa-1.0.19".lib;
    "so a dependency stays shared" =
      (crates true).transitive."itoa-1.0.19".lib.drvPath == (crates false).transitive."itoa-1.0.19".lib.drvPath;
    "without coverage nothing is instrumented" = !instrumented (crates false).lib;
    "a coverage build sees cfg(coverage)" = lib.elem "coverage" (crates true).lib.rustcArgs;
    "a coverage build sees cfg(coverage_nightly)" = lib.elem "coverage_nightly" (crates true).lib.rustcArgs;

    "without coverage there is no coverage report" = fails (workspace.test {package = "app";}).coverage;
    "test has no JUnit report" = fails (covering.test {package = "app";}).report;
    "nextest without junit has no JUnit report" = fails (covering.nextest {package = "app";}).report;
    "nextest with junit has one" =
      !fails
      (covering.nextest {
        package = "app";
        junit = true;
      }).report;
  };

  checks = {
    test = covered (covering.test {package = "app";}).coverage;
    nextest = covered (covering.nextest {package = "app";}).coverage;

    # A program built by the covering workspace is instrumented too, and
    # writes a profile wherever it runs.
    program = pkgs.runCommand "program" {} ''
      LLVM_PROFILE_FILE=$PWD/run.profraw ${covering.build {package = "app";}}/bin/app
      test -s run.profraw
      touch $out
    '';

    # A file is reported until `coverageIgnore` names it.
    ignore = pkgs.runCommand "ignore" {} ''
      grep -q '^SF:src/ignored.rs$' ${lcovOf covering {}}
      ! grep -q '^SF:src/ignored.rs$' ${lcovOf covering {coverageIgnore = ["^src/ignored\\.rs$"];}}
      touch $out
    '';

    # `#[coverage(off)]` leaves the function out, on a stable compiler.
    coverage-off = pkgs.runCommand "coverage-off" {} ''
      ! grep -q '3app12switched_off' ${lcovOf covering {}}
      touch $out
    '';
  };
}
