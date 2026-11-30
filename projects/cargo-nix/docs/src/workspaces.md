# Workspaces

A workspace is your source with its `Cargo.nix` and settings. Its commands build from it.

```nix
cargo = cargo-nix.lib.fromCargoLock {
  src = ./.;
  cargoNix = ./Cargo.nix;
  toolchain.pkgs = pkgs;
};
```

## Settings

[`fromCargoLock`](api-reference.md#cargo-nix.lib.fromCargoLock) takes a module of the workspace's
options, listed under [Workspace options](api-reference.md#workspace-options).

```nix
cargo = cargo-nix.lib.fromCargoLock {
  src = ./.;
  cargoNix = ./Cargo.nix;
  toolchain.pkgs = pkgs;
  profile = "dev";
};
```

[`cargo.extend`](api-reference.md#cargo.extend) returns a new workspace with another module added.
The original is untouched, so both can be used:

```nix
debug = cargo.extend { profile = "dev"; };

# in packages.${system}
server = cargo.build { package = "server"; };
server-debug = debug.build { package = "server"; };
```

`profile` is also an argument of every command, for one call alone:

```nix
cargo.build { package = "server"; profile = "dev"; }
```

## Features

Features follow the call, as in cargo.

- Dev-dependencies join only when a test, bench or example is selected.
- Packages selected together are resolved together, so a shared dependency gets the features all of
  them need.
- A plain feature name goes to every selected package that has it. `pkg/feature` names one.

```nix
cargo.build { package = "server"; features = [ "tls" ]; }
cargo.build { package = "server"; noDefaultFeatures = true; }
cargo.build { packages = [ "server" "cli" ]; features = [ "server/tls" ]; }
cargo.build { workspace = true; allFeatures = true; }
```

## Feature unification across calls

cargo-nix does not unify features between calls. Each call resolves features for the packages it
selects, exactly as `cargo build -p` does. Two calls that select different members can give a shared
dependency different features, and then it is built once for each set.

```nix
# tokio with the features server asks for.
server = cargo.build { package = "server"; };

# tokio with the features cli asks for. When they differ, tokio is built twice.
cli = cargo.build { package = "cli"; };
```

Cargo behaves the same way, which is why `cargo build -p server` after `cargo build -p cli` can
rebuild dependencies. Unifying across calls would build something other than what cargo builds for
the same command.

To share one build of each dependency, use
[cargo-hakari](https://docs.rs/cargo-hakari/latest/cargo_hakari/). It writes a `workspace-hack`
crate that depends on every shared dependency with the features of all members together, and makes
each member depend on it. Every call then resolves the same features, so the dependencies are the
same derivations.

nixpkgs has it. Add `pkgs.cargo-hakari` to your dev shell's packages, or open a shell with it:

```sh
nix shell nixpkgs#cargo-hakari
cargo hakari init workspace-hack
cargo hakari generate
cargo hakari manage-deps
nix run github:troymoder/cargo-nix#generate
```

Rerun `cargo hakari generate` when dependencies change, then regenerate `Cargo.nix`. To build once
without the unification, empty the crate with `manifest`, shown in
[Changing things](changing-things.md#manifests).

## Profiles

`[profile.*]` tables from the workspace manifest apply, with `package.<name>`, `package."*"` and
`build-override` in cargo's order.

```nix
cargo.build { package = "server"; profile = "profiling"; }
```

- The order is the call's `profile`, then the workspace's, then `release`. `bench` defaults to
  cargo's `bench` profile.
- `profile = "test"` is what `cargo test` uses.
- Build scripts and proc-macros are unoptimised unless `build-override` says otherwise, as in cargo.
- The profile settings that apply are in
  [`nix/crate/profile.nix`](https://github.com/troymoder/cargo-nix/blob/main/nix/crate/profile.nix).

## Pipelining

A crate that uses a library needs two things from it: its metadata (`.rmeta`), which describes the
library's types and functions, and its compiled code (`.rlib`). rustc writes the metadata early,
after type checking and before code generation. Compiling another library, or checking, linting or
documenting a crate, needs only the metadata. Linking a binary or a test needs the finished code.

Cargo starts a dependent as soon as its dependencies' metadata is written. See
[`build.pipelining`](https://doc.rust-lang.org/cargo/reference/config.html#buildpipelining). A
derivation's outputs only exist once it finishes, so cargo-nix compiles each library twice: once
stopping after the metadata, and once in full. A library that uses it, and `check`, `clippy` and
`doc`, start from the first.

The cost is that each library's front half, up to its metadata, runs twice. Cargo runs one rustc and
pays nothing extra. It helps when a clean build has long chains of libraries, and for `check`,
`clippy` and `doc`, which need no full library at all. It costs CPU and saves nothing when the
dependencies come from a binary cache, or when builds run one or two jobs at a time.

It is on by default. Turn it off for a workspace:

```nix
cargo-nix.lib.fromCargoLock { …; pipelining = false; }
cargo.extend { pipelining = false; }
```

A library whose two compiles differ makes its dependents fail to link with E0463.
[`checkDeterministic`](commands.md#checkdeterministic) finds it.

## Reading package data

Everything in `Cargo.nix` is available during evaluation, with nothing built.

```nix
cargo.data.packages.${cargo.data.members.server}   # name, version, features, targets, dependencies
cargo.resolve { package = "server"; }              # every crate's features, by `target` and `host`
cargo.crates { package = "server"; }               # the root crate, with `.transitive`
```

## Package metadata

A package's `[package.metadata]` table appears as `.metadata` in `cargo.data` when
`include-metadata` in `[workspace.metadata.cargo-nix]` picks the package. See
[Settings in Cargo.toml](generating.md#settings-in-cargotoml). It keeps settings that belong to a
crate in that crate's `Cargo.toml`, next to the code, where the flake can read them.

```toml
# crates/server/Cargo.toml
[package.metadata.deploy]
port = 8080
```

```nix
let
  server = cargo.data.packages.${cargo.data.members.server};
in
pkgs.dockerTools.buildLayeredImage {
  name = "server";
  config.Cmd = [ (lib.getExe (cargo.build { package = "server"; })) ];
  config.ExposedPorts."${toString server.metadata.deploy.port}/tcp" = { };
}
```

Crate changes can come from it too. Here each member lists the system libraries its build script
looks up, and one module serves them all:

```toml
# crates/server/Cargo.toml
[package.metadata.nix]
build-inputs = ["openssl", "zlib"]
```

```nix
withInputs = cargo.extend {
  # Every package whose metadata lists build inputs, by its name-version key.
  crates = { pkgs, lib, ... }:
    lib.mapAttrs
      (_: package: {
        buildScript.run.buildInputs = map (name: pkgs.${name}) package.metadata.nix.build-inputs;
      })
      (lib.filterAttrs (_: package: package ? metadata.nix.build-inputs) cargo.data.packages);
};
```

`cargo.data.packages` is keyed by `name-version`, which `crates` takes as it is. Reading it from
`cargo` inside `cargo.extend` reads the workspace before this module, so nothing refers to itself.
