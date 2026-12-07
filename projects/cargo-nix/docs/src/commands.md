# Commands

Each command mirrors a cargo subcommand and takes its flags as arguments.

| Function                   | Like                  | Does                                                                 |
| -------------------------- | --------------------- | -------------------------------------------------------------------- |
| `cargo.build`              | `cargo build`         | Compiles the selected targets and installs them.                     |
| `cargo.check`              | `cargo check`         | Compiles them up to metadata, linking nothing.                       |
| `cargo.clippy`             | `cargo clippy`        | Lints them. Dependencies are not linted.                             |
| `cargo.doc`                | `cargo doc`           | Documents the selected packages and their dependencies.              |
| `cargo.bench`              | `cargo bench`         | Compiles benchmarks into a program for `nix run`.                    |
| `cargo.test`               | `cargo test`          | See [Testing](testing.md).                                           |
| `cargo.nextest`            | `cargo nextest run`   | See [Testing](testing.md).                                           |
| `cargo.uiTest`             |                       | Checks UI tests. See [Testing](testing.md#ui-tests).                 |
| `cargo.semverChecks`       | `cargo semver-checks` | Fails on an API change the libraries' versions do not allow.         |
| `cargo.checkDeterministic` |                       | Fails when a library compiles to different metadata from run to run. |
| `cargo.deny`               | `cargo deny check`    | Checks Cargo.lock for advisories, licenses, bans and sources.        |

Each command's own arguments are in the API reference under [Commands](api-reference.md#commands).

## Choosing packages

Pass at most one. With none, the call selects what a plain `cargo build` at the root does: the
workspace's `default-members`, or every member without them.

| Argument    | Takes           | Like          | Selects                                  |
| ----------- | --------------- | ------------- | ---------------------------------------- |
| `package`   | a name          | `-p a`        | one member                               |
| `packages`  | a list of names | `-p a -p b`   | several, with features resolved together |
| `workspace` | `true`          | `--workspace` | every member                             |
| `exclude`   | a list of names | `--exclude a` | with `workspace`, every member but these |
| `src`       | a plain path    |               | the member whose `Cargo.toml` is there   |

```nix
cargo.build { package = "server"; }
cargo.build { packages = [ "server" "cli" ]; }
cargo.test { workspace = true; exclude = [ "tools" ]; }
cargo.build { src = ./crates/server; }   # the same as package = "server"
```

`src` only names the member. To change the files a crate is built from, set it once for every call,
as in [Files in a crate's build](changing-things.md#files-in-a-crates-build). A filtered source
given to a call is refused, since a crate built as another call's dependency would not see it.

## Choosing targets

| Argument     | `true`              | A list of names           |
| ------------ | ------------------- | ------------------------- |
| `lib`        | `--lib`             |                           |
| `bins`       | `--bins`            | `--bin a --bin b`         |
| `tests`      | `--tests`           | `--test a --test b`       |
| `benches`    | `--benches`         | `--bench a --bench b`     |
| `examples`   | `--examples`        | `--example a --example b` |
| `allTargets` | `--all-targets`     |                           |
| `doc`        | `--doc`, for `test` |                           |

```nix
cargo.build { package = "server"; bins = [ "server" "admin" ]; }
cargo.clippy { workspace = true; allTargets = true; }
```

A flag means what it means for that cargo subcommand:

|              | `build`, `check`, `clippy` | `test`                                                      |
| ------------ | -------------------------- | ----------------------------------------------------------- |
| none         | the lib and all bins       | unit tests of the lib and bins, integration tests, doctests |
| `lib = true` | the lib                    | the lib's unit tests                                        |
| `bins`       | those bins                 | those bins' unit tests                                      |
| `tests`      | those integration tests    | the same, run                                               |
| `benches`    | benches compiled as tests  | the same, run once                                          |
| `examples`   | those examples             | those examples, compiled and run as tests                   |

As in cargo:

- A bin brings the lib, and an integration test brings every bin.
- A target whose `required-features` are off is skipped by `true` and refused by name.
- `test = false` keeps a target out of a plain `test`, and naming it tests it anyway.

## Features and profile

| Argument            | Takes                   | Like                    | Default                 |
| ------------------- | ----------------------- | ----------------------- | ----------------------- |
| `features`          | a list of feature names | `--features a,b`        | `[ ]`                   |
| `noDefaultFeatures` | `true` or `false`       | `--no-default-features` | `false`                 |
| `allFeatures`       | `true` or `false`       | `--all-features`        | `false`                 |
| `profile`           | a profile name          | `--profile name`        | the workspace's profile |
| `meta`, `passthru`  | an attribute set        |                         | set on the result       |

A plain feature name goes to every selected package that has it, and `pkg/feature` names one, as
[Features](workspaces.md#features) describes. The workspace's profile is `release` unless
`fromCargoLock` sets `profile`, and `bench` uses `bench`.

```nix
cargo.build { package = "server"; features = [ "tls" "postgres" ]; profile = "dev"; }
cargo.build { packages = [ "server" "cli" ]; features = [ "server/tls" ]; }
cargo.build { workspace = true; allFeatures = true; }
cargo.build { package = "server"; meta.description = "The API server"; }
```

Any other argument is refused, so a typo, or an argument only another command takes, is caught.
Change the result's own derivation with `.overrideAttrs`.

## Results

Each result is one derivation that depends on every unit it selected, so building it builds them
all. Each unit is also on the result as a derivation of its own, so you can build or check just one:

| Attribute              | `build`, `check`, `clippy`         | `test`                             |
| ---------------------- | ---------------------------------- | ---------------------------------- |
| `.lib`                 | the library                        | the library, built normally        |
| `.bins.<name>`         | a binary                           | a binary, built normally           |
| `.examples.<name>`     | an example                         | an example, built normally         |
| `.libTest`             | the lib's unit tests, compiled     | the lib's unit tests, run          |
| `.binTests.<name>`     | a binary's unit tests, compiled    | a binary's unit tests, run         |
| `.tests.<name>`        | an integration test, compiled      | an integration test, run           |
| `.benches.<name>`      | a bench, compiled                  | a bench, run once as a test        |
| `.exampleTests.<name>` | an example compiled as a test      | an example's tests, run            |
| `.doctest`             | the doctests, compiled             | the doctests, run                  |
| `.packages.<package>`  | all of the above, for each package | all of the above, for each package |

The `test` column is the default test runner's, which runs each unit in a derivation of its own, so
a failing test does not recompile anything. The nextest runner runs all of them together in one
derivation, and its attributes are the compiled executables. A target the call did not select is
`null`, or missing from its set. With one package selected, the attributes sit on the result
directly. With several, they are only under `.packages`.

```nix
let
  server = cargo.build { package = "server"; };          # bin/server and bin/admin
  both = cargo.build { packages = [ "server" "cli" ]; };
  tests = cargo.test { package = "server"; };            # every test, each run on its own
in
{
  packages.${system} = {
    inherit server;
    admin = server.bins.admin;                           # bin/admin alone
    cli = both.packages.cli.bins.cli;                    # under .packages with several
  };

  checks.${system} = {
    inherit tests;
    api = tests.tests.api;                               # only the api integration test
    unit = tests.libTest;                                # only the lib's unit tests
  };
}
```

```sh
nix build .#checks.x86_64-linux.api   # compiles what api needs, and runs it
```

Every result also has:

- `.override`: the same call with some of its arguments changed. Settings change with
  `cargo.extend`. See [Changing things](changing-things.md#results).
- `.overrideAttrs`: changes the result's own derivation.

`build` installs what cargo leaves for you to use:

| Path            | Holds                                       |
| --------------- | ------------------------------------------- |
| `$out/bin`      | binaries                                    |
| `$out/examples` | examples, when selected                     |
| `$out/tests`    | integration test executables, when selected |
| `$out/benches`  | bench executables, when selected            |
| `$out/lib`      | a `cdylib` or `staticlib`                   |

A plain Rust library is compiled but not installed, as it is only useful to other Rust crates.
`check` and `clippy` results hold nothing, and succeed when every unit does. `test` results are
described in [Testing](testing.md).

## `checkDeterministic`

With [pipelining](workspaces.md#pipelining), a library is compiled twice, and its dependents are
compiled against one compile and linked with the other. A library whose two compiles differ, usually
from a macro whose output changes between runs, makes them fail to link with E0463. This check
compiles each selected library's metadata again and names each one that differs:

```nix
# in checks.${system}
metadata = cargo.checkDeterministic { workspace = true; };
```
