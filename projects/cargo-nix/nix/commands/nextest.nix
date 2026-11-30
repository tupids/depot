# `cargo nextest run`: compiles the same test executables as `test`, doctests
# included, and has nextest run all of them in one derivation. nextest gives
# each test a process of its own and writes the reports its configuration
# asks for, such as JUnit XML, under `$out/nextest`.
{
  lib,
  resolved,
  unitsFor,
  nameOf,
  derivationArguments,
  libTarget,
  crateName,
  targetTmpdir,
  tools,
  coverageReport,
  collectsCoverage,
  memberKeys,
  ...
}: args: let
  changes = import ../workspace/changes.nix {inherit lib;};
  inherit (resolved args "test") crates toolchain resolution;
  inherit (toolchain.host) pkgs;
  units = unitsFor {
    inherit crates args;
    verb = "test";
    tool = tools.cargo-nix-doctest;
  };
  only = lib.head crates;

  # The test executables of a package, under the names nextest gives them
  # when cargo builds them.
  binariesOf = crate: let
    inherit (crate.package) name;
    built = units.${name};
    group = kind: prefix: targets:
      lib.mapAttrsToList (target: unit: {
        id = "${name}::${prefix}${target}";
        name = target;
        inherit kind;
        directory = "${unit}";
      })
      targets;
  in
    lib.optional (built.libTest != null) {
      id = name;
      name = crateName (libTarget crate.package).name;
      kind = "lib";
      directory = "${built.libTest}";
    }
    ++ group "bin" "bin/" built.binTests
    ++ group "test" "" built.tests
    ++ group "bench" "bench/" built.benches
    ++ group "example" "example/" built.exampleTests
    ++ lib.optional (built.doctest != null) {
      kind = "doctest";
      directory = "${built.doctest}";
    };

  spec = {
    inherit (toolchain) triple;
    packages =
      map (crate: {
        inherit (crate.package) name version edition;
        manifest_dir = "${crate.runSource}";
        # A proc-macro's tests are built for this machine, as under cargo, so
        # nextest runs them without the target's runner.
        host = crate.isProcMacro;
        binaries = binariesOf crate;
      })
      crates;
  };

  name = "${nameOf crates args}-nextest";
  junit = args.junit or false;
  coverage = collectsCoverage;

  # Turns JUnit on in the default profile, which every other profile
  # inherits from. A tool's configuration ranks below the
  # repository's, so a `junit` setting in `config` wins.
  junitConfig = pkgs.writeText "nextest-junit.toml" ''
    [profile.default.junit]
    path = "junit.xml"
  '';

  arguments = lib.escapeShellArgs (
    lib.optionals (args ? config) [
      "--config-file"
      "${args.config}"
    ]
    ++ lib.optionals junit [
      "--no-fail-fast"
      "--tool-config-file"
      "cargo-nix:${junitConfig}"
    ]
    ++ (args.flags or [])
    ++ lib.optionals (args ? testArgs) (["--"] ++ args.testArgs)
  );

  passthru =
    lib.optionalAttrs (lib.length crates == 1) units.${only.package.name}
    // {
      packages = units;
    }
    // {
      # The run that kept going past failures, with `junit`.
      report =
        if junit
        then run
        else throw "cargo-nix: there is no JUnit report. Call nextest with `junit = true`.";

      # lcov.info for the run, when the workspace built it instrumented.
      coverage =
        if !coverage
        then throw "cargo-nix: no coverage was collected. Turn it on for the workspace with `coverage = true`, in fromCargoLock or with `cargo.extend { coverage = true; }`."
        else
          coverageReport {
            inherit toolchain resolution name;
            runs = [run];
            units = lib.concatMap (
              package:
                lib.filter (unit: unit != null) [
                  package.libTest
                  package.doctest
                ]
                ++ lib.concatMap lib.attrValues [
                  package.binTests
                  package.tests
                  package.benches
                  package.exampleTests
                ]
            ) (lib.attrValues units);
            members = memberKeys;
            ignore = args.coverageIgnore or [];
          };
    };

  # Runs every test. With `junit`, a failing run still succeeds, keeping the
  # report and the exit status for `verdict` to judge. The call's `run`
  # settings change it.
  run = changes.apply runAll (changes.ofArgument "nextest" (args.run or {}));
  runAll =
    pkgs.runCommand (
      if junit
      then "${name}-report"
      else name
    )
    {
      nativeBuildInputs = [
        pkgs.cargo-nextest
        tools.cargo-nix-nextest
      ];
      # Cargo's `[env]` reaches the tests it runs too.
      env = toolchain.env;
      spec = builtins.toJSON spec;
      passAsFile = ["spec"];
      passthru = lib.optionalAttrs (!junit) passthru;
    }
    ''
      # Tests were compiled with this scratch directory's path. Cargo would
      # have created it.
      mkdir -p ${targetTmpdir} $out
      ${lib.optionalString (
        toolchain.runner != null
      ) "export ${toolchain.runnerVariable}=${lib.escapeShellArg (toString toolchain.runner)}"}

      # A build log is not a terminal to draw a progress bar on.
      export NEXTEST_SHOW_PROGRESS=none

      # With coverage, each test process writes its own profile.
      ${lib.optionalString coverage ''
        mkdir -p $out/profiles
        export LLVM_PROFILE_FILE=$out/profiles/%p-%m.profraw
      ''}

      ${
        if junit
        then ''
          status=0
          cargo-nix-nextest --spec "$specPath" --root workspace -- ${arguments} > $out/output.log 2>&1 || status=$?
          cat $out/output.log
          echo "$status" > $out/exit-code

          # nextest writes it under the profile that ran.
          find workspace/target/nextest -name junit.xml -exec cp {} $out/junit.xml \;
        ''
        else ''
          cargo-nix-nextest --spec "$specPath" --root workspace -- ${arguments}
        ''
      }

      if [[ -d workspace/target/nextest ]]; then
        cp -r workspace/target/nextest $out/
      fi
    '';

  # Fails when the run did, without running anything again. Its output links
  # the report's files, and `.report` is the run itself.
  verdict =
    pkgs.runCommand name
    {
      report = run;
      inherit passthru;
    }
    ''
      status=$(< $report/exit-code)
      if [[ $status != 0 ]]; then
        tail -n 40 $report/output.log >&2
        echo "nextest failed with exit status $status. The report is in $report." >&2
        exit 1
      fi

      mkdir $out
      ln -s $report/* $out/
    '';
in
  assert lib.assertMsg (toolchain.canRun || toolchain.runner != null)
  "cargo-nix: this machine cannot run `${toolchain.triple}` executables. Give the toolchain a `runner`, or compile the tests with build { tests = true; }";
    derivationArguments "nextest" args (
      if junit
      then verdict
      else run
    )
