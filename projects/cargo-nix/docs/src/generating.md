# Keeping Cargo.nix current

`Cargo.nix` is generated from your `Cargo.toml` files and `Cargo.lock`. It lists every package with
its dependencies, features and targets, at the versions the lockfile pins. You check it in, and Nix
reads it to build without running cargo.

## When to regenerate

Regenerate after any change to a `Cargo.toml` or `Cargo.lock`, such as a dependency, a feature, a
profile or a member, and after adding a binary, test, bench or example file.

Editing source code never needs it.

## The generator

cargo-nix ships one generator for every workspace. Run it from anywhere inside yours:

```sh
nix run github:troymoder/cargo-nix#generate
git add Cargo.nix
```

It finds the workspace the way cargo does, from the current directory, and writes `Cargo.nix` next
to `Cargo.lock`. To keep the command short and the version pinned by your `flake.lock`, re-export
it, as in [Getting started](getting-started.md):

```nix
# in packages.${system}
generate = cargo-nix.packages.${system}.generate;
```

```sh
nix run .#generate
nix run .#generate -- --check   # write nothing, fail if Cargo.nix is stale
```

### Formatting

The generator does not lay the file out for reading. `--formatter` runs a formatter over the file
after writing it, with the file's path as the last argument:

```sh
nix run github:troymoder/cargo-nix#generate -- --formatter nixfmt
nix run github:troymoder/cargo-nix#generate -- --formatter "alejandra --quiet"
```

The formatter has to be on `PATH`. `--check` and `cargo.cargoNixCheck` compare the parsed file, so
formatting never makes it stale.

## Settings in `Cargo.toml`

The generator reads its settings from your workspace's `Cargo.toml`, so every run, the flake check
included, agrees on them. They go in `[workspace.metadata.cargo-nix]`. A single crate without a
`[workspace]` table uses `[package.metadata.cargo-nix]` instead. Cargo ignores both tables.

The whole format, with every key at its default:

```toml
[workspace.metadata.cargo-nix]
# Where Cargo.nix is written, relative to the workspace root.
path = "Cargo.nix"
# Whose [package.metadata] tables are copied into Cargo.nix.
include-metadata = false
```

| Key                | Takes                                    | Default       |
| ------------------ | ---------------------------------------- | ------------- |
| `path`             | a path relative to the workspace root    | `"Cargo.nix"` |
| `include-metadata` | `true`, `false`, `"members"`, or a table | `false`       |

Any other key is refused, so a misspelled setting fails instead of doing nothing.

### `path`

```toml
[workspace.metadata.cargo-nix]
path = "nix/Cargo.nix"
```

Point the workspace's `cargoNix` at the same file: `cargoNix = ./nix/Cargo.nix;`. `--output` on the
command line takes precedence.

### `include-metadata`

Copies packages' `[package.metadata]` tables into `Cargo.nix`, where the flake reads them as
`cargo.data.packages.<key>.metadata`. [Package metadata](workspaces.md#package-metadata) shows what
to do with them. They are left out by default, since a dependency's metadata, such as its docs.rs
settings, is rarely useful and makes the file larger.

```toml
[workspace.metadata.cargo-nix]
include-metadata = true # every package, dependencies included
include-metadata = false # none
include-metadata = "members" # only the workspace members
```

A table picks packages, as a profile's `package` table does. A key is a package name, which matches
every version, or `name-version` for one version. `"*"` sets every package not named. Without it,
those get none.

```toml
[workspace.metadata.cargo-nix.include-metadata]
"*" = false
server = true
openssl-sys = true
"openssl-sys-0.9.103" = false # this version only
```

A `name-version` key wins over a plain name. A key that matches no package in `Cargo.lock` is
refused. `--include-metadata` on the command line copies every package's, whatever the setting says.

## Catching a stale file

### In `nix flake check`

```nix
# in checks.${system}
cargo-nix = cargo.cargoNixCheck;
```

The check regenerates the file in a build and fails with a diff when it differs from the checked-in
one. It only reads your manifests and lockfile, so it is not rerun when code changes.

### In a pre-commit hook

```sh
nix run .#generate -- --check
```

This runs cargo directly, which is faster than building the check.

## Without a checked-in file

Give `cargoNix` the function that generates it instead of a file, and `Cargo.nix` is generated while
Nix evaluates your flake, so there is nothing to keep current:

```nix
cargo = cargo-nix.lib.fromCargoLock {
  src = ./.;
  cargoNix = cargo-nix.lib.generateCargoNix;
  toolchain.pkgs = pkgs;
};
```

The cost is import from derivation. Evaluation waits for a build, `nix flake show` and
`nix flake check --all-systems` need a builder for each system, and some binary caches and CI setups
refuse it. Only your manifests and lockfile are given to the generator, so editing code does not
rerun it.
