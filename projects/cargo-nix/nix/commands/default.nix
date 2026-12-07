/**
Each command mirrors a cargo subcommand and takes its flags as arguments.
These arguments are common to all of them.

Packages, pass at most one:

`package`
: One member, as `-p a`.

`packages`
: Several members, resolved together, as `-p a -p b`.

`workspace`
: `true` for all members, as `--workspace`.

`exclude`
: Members left out with `workspace = true`, as `--exclude`.

`src`
: The member whose `Cargo.toml` is in this directory, as a plain path. To
  change what a crate is built from, set `crates.<name>.src`, which reaches
  every call.

With none, the workspace's `default-members` are selected, or every member
without them.

Targets, each `true` for cargo's plural flag or a list of names for its
singular one:

`lib`
: `--lib`. Only `true` or `false`.

`bins`, `tests`, `benches`, `examples`
: `--bins` or `--bin a`, and so on.

`allTargets`
: `--all-targets`.

`doc`
: `--doc`, for `test` only.

Features and how to build:

`features`
: Feature names. A plain name goes to every selected package that has it,
  and `pkg/feature` names one.

`noDefaultFeatures`, `allFeatures`
: As `--no-default-features` and `--all-features`.

`profile`
: The cargo profile. Default: the workspace's.

`meta`, `passthru`
: Set on the result.

Any other argument is refused, including one that only another command
takes, such as `runner` on `build`.

Every result has `.override`, which runs the same command with some of its
arguments changed. Settings change with `cargo.extend`. The commands build
for the host, and `cargo.toolchain.<name>` has the same commands for each
target of the workspace's toolchain.
*/
shared: {
  /**
  `cargo build`: compiles the selected targets. Binaries go to `$out/bin`,
  test executables to `$out/tests` and `$out/benches`, examples to
  `$out/examples`, and a `cdylib` or `staticlib` to `$out/lib`. A plain Rust
  library is compiled but not installed.

  For one package, `meta` comes from its Cargo.toml: `description`,
  `homepage` (or `repository`), and `license`, with each SPDX id nixpkgs
  knows. `meta.mainProgram` is the binary `cargo run` would start, so
  `nix run` and `lib.getExe` find it: the package's `default-run`, or the
  only binary built. With several and no `default-run`, it is left unset. A
  `meta` argument wins over all of these.

  Every target is its own derivation on the result: `.lib`,
  `.bins.<name>`, `.examples.<name>`, `.libTest`, `.binTests.<name>`,
  `.tests.<name>` and `.benches.<name>`. With several packages selected,
  they are under `.packages.<package>`.

  # Example

  ```nix
  packages.${system} = {
    # Every member's binaries, as a plain `cargo build` at the root.
    default = cargo.build { };

    # `cargo build -p server --bin server --bin admin --features tls`
    server = cargo.build {
      package = "server";
      bins = [ "server" "admin" ];
      features = [ "tls" ];
      # Two binaries, so `nix run .#server` needs to be told which, unless
      # Cargo.toml sets `default-run`.
      meta.mainProgram = "server";
    };
  };
  ```
  */
  build = import ./build.nix shared;

  /**
  `cargo check`: compiles the selected targets up to their metadata, and
  links nothing.

  # Example

  ```nix
  # `cargo check --workspace --all-targets`, as a flake check.
  checks.${system}.check = cargo.check { workspace = true; allTargets = true; };
  ```
  */
  check = import ./check.nix shared;

  /**
  Compiles the metadata of each selected package's library a second time,
  and fails naming each one whose two compiles differ. Dependencies are not
  checked. Dependents are compiled against a library's metadata and linked
  with its code, so such a library makes them fail to link with E0463. A
  macro whose output changes between runs is the usual cause. A build script
  runs once and both compiles read its output, so it cannot cause this. The
  build itself is unchanged, so this is a check to run in CI.

  Only plain Rust libraries are compared. Their metadata is compiled for the
  check whether or not the workspace's `pipelining` uses it.

  Each library's check is in `passthru.checks`, by crate key.

  # Example

  ```nix
  checks.${system}.metadata = cargo.checkDeterministic { workspace = true; };
  ```
  */
  checkDeterministic = import ./check-deterministic.nix shared;

  /**
  `cargo clippy`: lints the selected targets. Dependencies are not linted.
  `[lints]` and `[workspace.lints]` apply. A `clippy.toml` in the workspace
  is not read, so clippy's configuration is given with `config`.

  # Inputs

  `flags`
  : Passed to `clippy-driver`. Default `[ "-Dwarnings" ]`, so any warning
    fails.

  `config`
  : A clippy configuration file, used for every crate. A path, or a string
    naming a file, such as `"${src}/clippy.toml"` in a fetched source.

  # Example

  ```nix
  checks.${system} = {
    # `cargo clippy --workspace --all-targets -- -Dwarnings`
    clippy = cargo.clippy { workspace = true; allTargets = true; };

    # Pedantic lints for one package, without failing on warnings.
    clippy-pedantic = cargo.clippy {
      package = "server";
      flags = [ "-Wclippy::pedantic" ];
    };
  };
  ```
  */
  clippy = import ./clippy.nix shared;

  /**
  `cargo doc`: documents the selected packages and their dependencies. The
  result is what `cargo doc` leaves in `target/doc`. Crate directories are
  links into the store, so copy with `cp -rL`.

  # Inputs

  `noDeps`
  : Only the selected packages. Default `false`.

  `json`
  : rustdoc's JSON, one `<crate>.json` per crate, instead of HTML. Default
    `false`.

  `flags`
  : Extra rustdoc arguments for the selected packages.

  # Example

  ```nix
  packages.${system} = {
    # `cargo doc --workspace --no-deps`, ready to publish with `cp -rL`.
    docs = cargo.doc { workspace = true; noDeps = true; };

    # rustdoc's JSON for one crate, for tools that read the API.
    api-json = cargo.doc { package = "core"; noDeps = true; json = true; };
  };
  ```
  */
  doc = import ./doc.nix shared;

  /**
  `cargo bench`: a program for `nix run` that runs every selected benchmark
  with `--bench` and the arguments it is given, in the current directory.
  Without target flags it selects what `cargo bench` does. The default
  profile is cargo's `bench`.

  # Example

  ```nix
  # `nix run .#benchmarks -- --save-baseline main` runs core's benches here.
  packages.${system}.benchmarks = cargo.bench { package = "core"; };
  ```
  */
  bench = import ./bench.nix shared;

  /**
  `cargo test`: compiles the selected targets as tests and has a runner run
  them. The default runner, `cargo.runners.default`, runs each test
  executable in a derivation of its own, so a failing run does not
  recompile. The result is the runner's, and with coverage on in the
  workspace, `.coverage` holds `lcov.info`.

  # Inputs

  `runner`
  : How the tests run, as one of [`cargo.runners`](#test-runners) called
    with its arguments, such as `cargo.runners.nextest { config = ./nextest.toml; }`.
    Default `cargo.runners.default {}`.

  `testArgs`
  : Passed to every test executable.

  `run`
  : Where the tests run: `env`, `nativeBuildInputs`, `buildInputs` and
    `overrideAttrs`, as a crate's `buildScript.run` takes them. For a test
    that reads a variable or starts a program while it runs. What a test
    needs to compile, such as a value read with `env!` or a library it
    links, is set on the target being tested instead, such as
    `crates.<name>.lib.test` or `crates.<name>.test.<test>`.

  `coverageIgnore`
  : Regular expressions for files to leave out of the coverage report.

  # Example

  ```nix
  checks.${system} = {
    # `cargo test --workspace`: unit tests, integration tests and doctests.
    tests = cargo.test { workspace = true; };

    # One integration test, skipping the slow cases.
    api = cargo.test {
      package = "server";
      tests = [ "api" ];
      testArgs = [ "--skip" "slow" ];
    };
  };
  ```
  */
  test = import ./test.nix shared;

  /**
  `cargo nextest run`: `test` with the runner
  [`cargo.runners.nextest`](#cargo.runners.nextest), which runs every test
  executable, doctests included, under nextest in one derivation. It takes
  `test`'s arguments, and the runner's `config` and `flags`.

  # Example

  ```nix
  checks.${system}.tests = cargo.nextest {
    workspace = true;
    config = ./.config/nextest.toml;
  };
  ```
  */
  nextest = import ./nextest.nix shared;

  /**
  `cargo semver-checks`: compares the public API of each selected package's
  library with the same library in `baseline`, using
  [cargo-semver-checks](https://github.com/obi1kenobi/cargo-semver-checks),
  and fails on a change the two versions in Cargo.toml do not allow. Both
  sides are read from `doc`'s rustdoc JSON, with the call's features. A
  selected package without a library is skipped.

  # Inputs

  `baseline`
  : The workspace to compare with, such as an earlier revision of this one
    from `fromCargoLock`. Its packages are found by name.

  # Example

  ```nix
  checks.${system}.semver = cargo.semverChecks {
    package = "api";
    baseline = cargo-nix.lib.fromCargoLock {
      src = previous-release;
      cargoNix = "${previous-release}/Cargo.nix";
      toolchain.pkgs = pkgs;
    };
  };
  ```
  */
  semverChecks = import ./semver-checks.nix shared;

  /**
  Checks UI tests: each `.rs` file in `dir`, in a derivation of its own,
  compiled as one of the package's integration tests would be, against its
  lib, dependencies and dev-dependencies. Headers and annotations in the
  file, in the syntax of [ui_test](https://github.com/oli-obk/ui_test), say
  what rustc must report, so no rendered output is checked in.

  `//@` headers at the top:

  `check-pass`
  : It compiles. The default without `//~ ERROR` annotations.

  `check-fail`
  : It fails to compile. The default with them.

  `run-pass`
  : It compiles as a test harness, and its `#[test]` functions pass.

  `edition: <year>`, `compile-flags: <flags>`
  : Its edition, by default the package's, and extra rustc flags.

  `expand`
  : Its code with macros expanded must equal the checked-in
    `<name>.expanded.rs`.

  `//~ LEVEL message` annotations mark a diagnostic on their line, `//~^`
  on the line above, `//~v` on the line below, with more `^` or `v` for
  further, and `//~|` at the same place as the annotation before. `LEVEL` is
  `ERROR`, `WARN`, `NOTE` or `HELP`, and the message is part of rustc's, or
  a regular expression written `/…/`. `//~ E0308` matches an error by its
  code. Every annotation must match, and every error and warning must be
  annotated. Notes and helps may be left out.

  The result has each file's check as `.tests.<name>`, and `.bless`, a
  program that writes the `.expanded.rs` files. Run it in `dir`.

  # Inputs

  `dir`
  : The directory of the UI tests, as a path.

  # Example

  ```nix
  checks.${system}.ui = cargo.uiTest { package = "macros"; dir = ./macros/tests/ui; };
  ```

  ```rust
  //@ edition: 2024
  fn main() {
      let x: u32 = "no";
      //~^ ERROR mismatched types
  }
  ```
  */
  uiTest = import ./ui-test.nix shared;
}
