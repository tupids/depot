# Getting started

In this example we add cargo-nix to an existing Rust project. At the end, `nix build` builds your
binaries, `nix flake check` runs your tests and clippy, and a check fails when `Cargo.nix` falls
behind `Cargo.lock`.

## 1. Add the input

```nix
{
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    cargo-nix = {
      url = "github:troymoder/cargo-nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };
}
```

## 2. Wire it into your outputs

This is a complete `flake.nix` for one system. It makes a toolchain and a workspace, and re-exports
cargo-nix's generator, the program that writes `Cargo.nix`.

```nix
{
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    cargo-nix = {
      url = "github:troymoder/cargo-nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    { nixpkgs, cargo-nix, ... }:
    let
      system = "x86_64-linux";
      pkgs = nixpkgs.legacyPackages.${system};

      # Your workspace. Its dependency graph is read from Cargo.nix.
      cargo = cargo-nix.lib.fromCargoLock {
        src = ./.;
        cargoNix = ./Cargo.nix;
        # What compiles your code: nixpkgs' rustc for this machine.
        toolchain.pkgs = pkgs;
      };
    in
    {
      packages.${system} = {
        default = cargo.build { workspace = true; };
        generate = cargo-nix.packages.${system}.generate;
      };

      checks.${system} = {
        tests = cargo.test { workspace = true; };
        clippy = cargo.clippy { workspace = true; allTargets = true; };
        cargo-nix = cargo.cargoNixCheck;
      };
    };
}
```

## 3. Generate `Cargo.nix`

`Cargo.nix` describes your packages, their dependencies, features and targets, with the versions
`Cargo.lock` pins. Nix reads it instead of running cargo. Write it once with the `generate` package
you just added, from anywhere inside your workspace:

```sh
nix run .#generate
git add Cargo.nix
```

The `git add` matters: a flake only sees files git knows about, so an untracked `Cargo.nix` looks
missing to Nix.

## 4. Build and test

```sh
nix build            # every member's binaries, in ./result/bin
nix flake check      # tests, clippy, and whether Cargo.nix is current
```

Each target of each crate is its own derivation, so the second build after a change only recompiles
what changed and what depends on it.

## 5. Keep `Cargo.nix` current

Run `nix run .#generate` whenever a `Cargo.toml` or `Cargo.lock` changes, or you add a target such
as a new binary. Editing code does not need it.

If you forget, the `cargo-nix` check from step 2 fails and prints the difference. See
[Keeping Cargo.nix current](generating.md) for CI and pre-commit setups.

## Next

- [Common tasks](common-tasks.md) has copyable recipes: running a binary, several systems, cross
  compiling, toolchains from `rust-toolchain.toml`, native libraries, Docker images, CI.
- [Commands](commands.md) explains choosing packages and targets the way cargo's flags do.
