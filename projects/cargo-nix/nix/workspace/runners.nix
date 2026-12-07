/**
A runner runs the test executables `test` compiled: `test { runner =
cargo.runners.<name> { … }; }`. Each is called with its own arguments,
then with the tests, and returns the derivation that is the result of
`test`. The tests are a set of:

`name`
: The name `test` gives its result.

`crates`
: The selected crates, each with `package`, `runSource`, the package's
  directory, and `isProcMacro`, true when its tests run on the build machine.

`units`
: The compiled test executables of each crate by package name: `libTest`,
  `binTests`, `tests`, `benches`, `exampleTests` and `doctest`, as on the
  result of `build { tests = true; }`.

`toolchain`
: The platform the tests were compiled for, with its `runner`,
  `runnerVariable` and `env`. `toolchain.host.pkgs` builds on this machine.

`testArgs`
: Arguments for every test executable.

`coverage`
: True when the executables write coverage profiles. A runner points
  `LLVM_PROFILE_FILE` into `$out/profiles` of each derivation that runs
  them, and sets `passthru.runs` to those derivations when they are not the
  result itself.

`targetTmpdir`
: The path tests were compiled to find as `CARGO_TARGET_TMPDIR`, which the
  runner creates.

`withRun`
: Applies the call's `run` settings to a derivation that runs tests.

`args`
: The arguments of the `test` call.

`tools`
: cargo-nix's helper programs, built for this machine.

A runner of your own is a function of the tests, given as `runner`
without registering it anywhere.
*/
{lib}: let
  inherit (import ./results.nix {inherit lib;}) join;
  inherit (import ./units.nix {inherit lib;}) testsOf;
  inherit (import ../crate/names.nix {inherit lib;}) libTarget crateName;
in {
  /**
  Runs each test executable in a derivation of its own, in its package's
  directory, with `testArgs`. A failing run does not recompile, and a
  passing run is cached. It takes no arguments.

  Each run is on the result, as `.libTest`, `.binTests.<name>`,
  `.tests.<name>`, `.benches.<name>`, `.exampleTests.<name>` and
  `.doctest`, each with `.executable`.

  # Example

  ```nix
  checks.${system}.tests = cargo.test {
    workspace = true;
    runner = cargo.runners.default {};
  };
  ```
  */
  default = arguments: tests: let
    inherit (tests) toolchain coverage;

    run = crate: executable:
      tests.withRun (toolchain.host.pkgs.runCommand "${executable.name}-run"
        {
          inherit executable;
          # Cargo's `[env]` reaches the tests it runs too.
          inherit (toolchain) env;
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
          mkdir -p ${tests.targetTmpdir}

          # With coverage, each process the tests start writes its own profile.
          ${lib.optionalString coverage ''
            mkdir -p $out/profiles
            export LLVM_PROFILE_FILE=$out/profiles/%p-%m.profraw
          ''}

          # Cargo runs a test from its package directory.
          cd "$CARGO_MANIFEST_DIR"
          for test in "$executable"/tests/* "$executable"/benches/*; do
            if [[ -x $test ]]; then
              $runner "$test" ${lib.escapeShellArgs tests.testArgs}
            fi
          done

          ${lib.optionalString (!coverage) "touch $out"}
        '');

    runs = lib.listToAttrs (
      map (
        crate: let
          built = tests.units.${crate.package.name};
          maybe = unit:
            if unit == null
            then null
            else run crate unit;
        in
          lib.nameValuePair crate.package.name (
            built
            // {
              libTest = maybe built.libTest;
              binTests = lib.mapAttrs (_: run crate) built.binTests;
              tests = lib.mapAttrs (_: run crate) built.tests;
              benches = lib.mapAttrs (_: run crate) built.benches;
              exampleTests = lib.mapAttrs (_: run crate) built.exampleTests;
              doctest = maybe built.doctest;
            }
          )
      )
      tests.crates
    );

    result = join {
      inherit toolchain;
      inherit (tests) crates args;
      suffix = "-tests";
      units = runs;
      script = "touch $out";
    };
  in
    assert lib.assertMsg (arguments == {}) "cargo-nix: the default runner takes no arguments.";
      result.overrideAttrs (old: {
        passthru = old.passthru // {runs = lib.concatMap testsOf (lib.attrValues runs);};
      });

  /**
  Runs every test executable in one derivation under
  [cargo-nextest](https://nexte.st), which gives each test a process of its
  own. Reports a nextest profile writes, such as the JUnit XML of
  `[profile.default.junit]`, land in `$out/nextest/<profile>/`.
  `cargo.nextest` is `test` with this runner.

  # Inputs

  `config`
  : A nextest configuration file.

  `flags`
  : Passed to `cargo nextest run`, such as `[ "-E" "test(api)" ]`.

  # Example

  ```nix
  checks.${system}.tests = cargo.test {
    workspace = true;
    runner = cargo.runners.nextest { config = ./.config/nextest.toml; };
  };
  ```
  */
  nextest = arguments: tests: let
    inherit (tests) crates units toolchain coverage;
    inherit (toolchain.host) pkgs;
    inherit (tests) tools;
    own = ["config" "flags"];
    unknown = lib.subtractLists own (lib.attrNames arguments);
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

    name = "${tests.name}-nextest";

    commandLine = lib.escapeShellArgs (
      lib.optionals (arguments ? config) [
        "--config-file"
        "${arguments.config}"
      ]
      ++ (arguments.flags or [])
      ++ lib.optionals (tests.testArgs != []) (["--"] ++ tests.testArgs)
    );

    passthru =
      lib.optionalAttrs (lib.length crates == 1) units.${only.package.name}
      // {
        packages = units;
      };

    run = tests.withRun (pkgs.runCommand name
      {
        nativeBuildInputs = [
          pkgs.cargo-nextest
          tools.cargo-nix-nextest
        ];
        # Cargo's `[env]` reaches the tests it runs too.
        inherit (toolchain) env;
        spec = builtins.toJSON spec;
        passAsFile = ["spec"];
        inherit passthru;
      }
      ''
        # Tests were compiled with this scratch directory's path. Cargo would
        # have created it.
        mkdir -p ${tests.targetTmpdir} $out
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

        cargo-nix-nextest --spec "$specPath" --root workspace -- ${commandLine}

        if [[ -d workspace/target/nextest ]]; then
          cp -r workspace/target/nextest $out/
        fi
      '');
  in
    assert lib.assertMsg (unknown == []) "cargo-nix: the nextest runner takes no argument `${lib.head (unknown ++ [""])}`. It takes ${lib.concatStringsSep ", " own}."; run;
}
