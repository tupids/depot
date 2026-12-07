# `cargo test`: compiles the selected targets as tests and hands the
# executables to a runner, which runs them. nix/workspace/runners.nix lists
# what a runner is given.
{
  lib,
  resolved,
  unitsFor,
  testsOf,
  nameOf,
  derivationArguments,
  targetTmpdir,
  tools,
  coverageReport,
  collectsCoverage,
  memberKeys,
  ...
}: args: let
  changes = import ../workspace/changes.nix {inherit lib;};
  runners = import ../workspace/runners.nix {inherit lib;};
  inherit (resolved args "test") crates toolchain resolution;
  units = unitsFor {
    inherit crates args;
    verb = "test";
    tool = tools.cargo-nix-doctest;
  };
  runChanges = changes.ofArgument "test" (args.run or {});
  runner = args.runner or (runners.default {});

  result = runner {
    name = nameOf crates args;
    inherit crates units toolchain targetTmpdir args tools;
    coverage = collectsCoverage;
    testArgs = args.testArgs or [];
    withRun = drv: changes.apply drv runChanges;
  };
in
  assert lib.assertMsg (toolchain.canRun || toolchain.runner != null)
  "cargo-nix: this machine cannot run `${toolchain.triple}` executables. Give the toolchain a `runner`, or compile the tests with build { tests = true; }";
  assert lib.assertMsg (lib.isFunction runner) "cargo-nix: `test`'s `runner` is a runner called with its arguments, such as `cargo.runners.default {}`.";
    derivationArguments "test" args (
      result.overrideAttrs (old: {
        passthru =
          old.passthru
          // {
            # lcov.info for the runs, when the workspace built them instrumented.
            coverage =
              if collectsCoverage
              then
                coverageReport {
                  inherit toolchain resolution;
                  inherit (result) name;
                  runs = old.passthru.runs or [result];
                  units = lib.concatMap testsOf (lib.attrValues units);
                  members = memberKeys;
                  ignore = args.coverageIgnore or [];
                }
              else throw "cargo-nix: no coverage was collected. Turn it on for the workspace with `coverage = true`, in fromCargoLock or with `cargo.extend { coverage = true; }`.";
          };
      })
    )
