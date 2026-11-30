# Testing

## `test`

Compiles the selected targets as tests and runs each executable in a derivation of its own. A
failing run does not recompile, and a passing run is cached.

```nix
checks.tests = cargo.test { workspace = true; };
cargo.test { package = "server"; tests = [ "api" ]; testArgs = [ "--skip" "slow" ]; }
```

Its options are in [`cargo.test`](api-reference.md#cargo.test). Target selection is in
[Commands](commands.md#choosing-targets).

- Each run is on the result, as `.libTest`, `.binTests.<name>`, `.tests.<name>` and `.doctest`, each
  with `.executable`.
- `cargo.build { tests = true; }` compiles the tests without running them.
- Tests run from the package's directory, which is read-only. `CARGO_TARGET_TMPDIR` is created
  before each run.
- Testing for another target needs a `runner` on that target in the toolchain. A proc-macro's tests
  run on the host.

### Where tests run

A test that reads a variable or starts a program while it runs needs it where it runs, not where it
compiles. The call's `run` sets it, for each test run of a `test` call and for the `nextest` run:

```nix
checks.${system}.tests = cargo.test {
  workspace = true;
  run = {
    env.DATABASE_URL = "postgres://localhost/test";
    nativeBuildInputs = [ pkgs.git ];
  };
};
```

What a test needs to compile, such as a value read with `env!` or a library it links, is a setting
of the target being tested instead: `crates.<name>.lib.test.env` for the lib's unit tests,
`crates.<name>.test.<test>.env` for an integration test, and `.buildInputs` likewise. See
[Changing things](changing-things.md#what-each-part-reaches).

## Doctests

Doctests run when no target is chosen, as under `cargo test`, and alone with `doc = true`.

```nix
cargo.test { package = "core"; doc = true; }
```

Each lib's doctests compile in one derivation and run in another. Every kind works: `should_panic`,
`compile_fail`, `no_run`, `ignore`, `standalone_crate` and `test_harness`.

## `nextest`

Compiles the same executables as `test` and runs them all under nextest in one derivation.

```nix
checks.tests = cargo.nextest { workspace = true; config = ./.config/nextest.toml; };
```

Its options are in [`cargo.nextest`](api-reference.md#cargo.nextest). Selection is the same as
`test`, doctests included. Reports a nextest profile writes land in `$out/nextest/<profile>/`.

### JUnit

With `junit = true`, the run is split so CI gets JUnit whether or not the tests pass.

- `.report`: Runs every test and always builds, holding `junit.xml`, `exit-code` and `output.log`.
- _the result_: Fails only when the tests did, and links the same files.

```sh
nix build .#checks.x86_64-linux.tests.report -o report   # always succeeds
nix build .#checks.x86_64-linux.tests                    # fails the job if a test failed
```

The second command reuses the report, so the tests run once. A failing report is cached like any
build, so rerun a flaky failure with `nix build --rebuild`.

Without `junit`, and always on `test`, `.report` fails to evaluate.

## Coverage

Coverage is a workspace setting. With it, every command compiles the members instrumented, and the
results of `test` and `nextest` offer `.coverage` with `lcov.info`.

```nix
covering = cargo.extend { coverage = true; };
checks.tests = covering.nextest { workspace = true; junit = true; };
```

```sh
nix build .#checks.x86_64-linux.tests.coverage -o coverage   # coverage/lcov.info
```

`coverageIgnore` on `test` or `nextest` takes regular expressions for files to leave out of the
report.

- Only members are instrumented. Dependencies stay shared, and the report names only the workspace's
  files, by workspace path.
- Integration tests and doctests count. Programs from `build` write profiles wherever they run.
- `llvm-profdata` and `llvm-cov` come from rustc's LLVM. A rust-overlay bundle needs
  `extensions = [ "llvm-tools" ];`.
- Without the setting, `.coverage` fails to evaluate.

### Compared with cargo-llvm-cov

Coverage follows [cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov) closely, so a report
from either should look the same. Both:

- compile with rustc's
  [`-C instrument-coverage`](https://doc.rust-lang.org/rustc/instrument-coverage.html) and set
  `cfg(coverage)` and `cfg(coverage_nightly)`;
- merge the runs' `.profraw` files with `llvm-profdata merge -sparse`;
- export them with `llvm-cov export -format=lcov`, without dependencies' or the standard library's
  files;
- take further files to leave out as regular expressions: `coverageIgnore` here, and
  `--ignore-filename-regex` there.

They differ in a few defaults:

|                                            | cargo-nix                                                             | cargo-llvm-cov                                |
| ------------------------------------------ | --------------------------------------------------------------------- | --------------------------------------------- |
| Proc-macros and build scripts              | not instrumented, since they would write profiles during the build    | covered, through the `RUSTC_WRAPPER` it sets  |
| Doctests                                   | covered                                                               | only with `--doctests` and a nightly compiler |
| `cfg(coverage_nightly)`                    | always, because instrumented members compile with `RUSTC_BOOTSTRAP=1` | only with a nightly compiler                  |
| Files in `tests/`, `examples/`, `benches/` | in the report                                                         | left out                                      |

To leave those directories out as cargo-llvm-cov does:

```nix
cargo.test { workspace = true; coverageIgnore = [ "(^|/)(tests|examples|benches)/" ]; }
```

### Excluding code

As with [cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov#exclude-code-from-coverage),
coverage builds set `cfg(coverage)` and `cfg(coverage_nightly)`. The `coverage` attribute works on
stable, because instrumented members are compiled with `RUSTC_BOOTSTRAP=1`.

```rust
#![cfg_attr(coverage_nightly, feature(coverage_attribute))]

#[cfg_attr(coverage_nightly, coverage(off))]
fn debug_only() {}

#[cfg(not(coverage))]
fn never_measured() {}
```

Declare both cfgs so other builds do not warn:

```toml
[lints.rust]
unexpected_cfgs = { level = "warn", check-cfg = ["cfg(coverage)", "cfg(coverage_nightly)"] }
```

For HTML, run `genhtml` from the `lcov` package on `lcov.info` at the repository root.
