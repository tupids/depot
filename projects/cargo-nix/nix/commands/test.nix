# `cargo test`: compiles the selected targets as tests and runs each one in
# a derivation of its own, so a failing run does not recompile.
{
  lib,
  resolved,
  unitsFor,
  join,
  derivationArguments,
  targetTmpdir,
  tools,
  coverageReport,
  collectsCoverage,
  memberKeys,
  ...
}: args: let
  changes = import ../workspace/changes.nix {inherit lib;};
  inherit (resolved args "test") crates toolchain resolution;
  coverage = collectsCoverage;
  units = unitsFor {
    inherit crates args;
    verb = "test";
    tool = tools.cargo-nix-doctest;
  };
  # The call's `run` settings change where each executable runs.
  runChanges = changes.ofArgument "test" (args.run or {});
  run = crate: executable:
    changes.apply (toolchain.host.pkgs.runCommand "${executable.name}-run"
      {
        inherit executable;
        # Cargo's `[env]` reaches the tests it runs too.
        env = toolchain.env;
        # A proc-macro's tests are built for this machine, as under cargo.
        runner = lib.optionalString (!crate.isProcMacro) (toString toolchain.runner);
        passthru = {
          inherit executable;
        };
      }
      ''
        export CARGO_MANIFEST_DIR=${crate.runSource}
        export CARGO_PKG_NAME=${lib.escapeShellArg crate.package.name}
        export CARGO_PKG_VERSION=${lib.escapeShellArg crate.package.version}
        export ${toolchain.runnerVariable}="$runner"

        # Tests were compiled with this scratch directory's path. Cargo would
        # have created it.
        mkdir -p ${targetTmpdir}

        # With coverage, each process the tests start writes its own profile.
        ${lib.optionalString coverage ''
          mkdir -p $out/profiles
          export LLVM_PROFILE_FILE=$out/profiles/%p-%m.profraw
        ''}

        # Cargo runs a test from its package directory.
        cd "$CARGO_MANIFEST_DIR"
        for test in "$executable"/tests/* "$executable"/benches/*; do
          if [[ -x $test ]]; then
            $runner "$test" ${lib.escapeShellArgs (args.testArgs or [])}
          fi
        done

        ${lib.optionalString (!coverage) "touch $out"}
      '')
    runChanges;
  runs = lib.listToAttrs (
    map (
      crate: let
        built = units.${crate.package.name};
      in
        lib.nameValuePair crate.package.name (
          built
          // {
            libTest =
              if built.libTest == null
              then null
              else run crate built.libTest;
            binTests = lib.mapAttrs (_: run crate) built.binTests;
            tests = lib.mapAttrs (_: run crate) built.tests;
            benches = lib.mapAttrs (_: run crate) built.benches;
            exampleTests = lib.mapAttrs (_: run crate) built.exampleTests;
            doctest =
              if built.doctest == null
              then null
              else run crate built.doctest;
          }
        )
    )
    crates
  );

  # Every run, from the groups each package has.
  allRuns = lib.concatMap (
    package:
      lib.filter (run: run != null) [
        package.libTest
        package.doctest
      ]
      ++ lib.concatMap lib.attrValues [
        package.binTests
        package.tests
        package.benches
        package.exampleTests
      ]
  ) (lib.attrValues runs);
  result = join {
    inherit toolchain crates args;
    suffix = "-tests";
    units = runs;
    script = "touch $out";
  };
in
  assert lib.assertMsg (toolchain.canRun || toolchain.runner != null)
  "cargo-nix: this machine cannot run `${toolchain.triple}` executables. Give the toolchain a `runner`, or compile the tests with build { tests = true; }";
    derivationArguments "test" args (
      result.overrideAttrs (old: {
        passthru =
          old.passthru
          // {
            # JUnit comes from nextest, which runs every test in one place.
            report = throw "cargo-nix: `test` writes no JUnit report. Use `nextest` with `junit = true`.";

            # lcov.info for the runs, when the workspace built them instrumented.
            coverage =
              if coverage
              then
                coverageReport {
                  inherit toolchain resolution;
                  name = result.name;
                  runs = allRuns;
                  units = map (run: run.executable) allRuns;
                  members = memberKeys;
                  ignore = args.coverageIgnore or [];
                }
              else throw "cargo-nix: no coverage was collected. Turn it on for the workspace with `coverage = true`, in fromCargoLock or with `cargo.extend { coverage = true; }`.";
          };
      })
    )
