# cargo-nix

Builds a cargo workspace with Nix, one derivation per `rustc` invocation. Cargo is not used at build
time.

```nix
cargo = cargo-nix.lib.fromCargoLock {
  src = ./.;
  cargoNix = ./Cargo.nix;
  toolchain.pkgs = pkgs;
};

packages.server = cargo.build { package = "server"; };
checks.tests = cargo.test { workspace = true; };
checks.clippy = cargo.clippy { workspace = true; allTargets = true; };
```

Each call reads like the cargo command it mirrors, and selects what that command would.

## How it differs

|                                                                                                           | Builds with               | Unit of caching           |
| --------------------------------------------------------------------------------------------------------- | ------------------------- | ------------------------- |
| nixpkgs `buildRustPackage`, [naersk](https://github.com/nix-community/naersk), [crane](https://crane.dev) | cargo, in a sandbox       | all dependencies together |
| [crate2nix](https://github.com/nix-community/crate2nix)                                                   | nixpkgs' `buildRustCrate` | one crate                 |
| [cargo2nix](https://github.com/cargo2nix/cargo2nix)                                                       | cargo, once per crate     | one crate                 |
| cargo-nix                                                                                                 | `rustc` directly          | one compiler invocation   |

- **Finer caching.** A build script's compile and run, the library, each binary, each test
  executable and each clippy or doc run are separate derivations.
- **Cargo's answers.** Features and target selection follow cargo, and flake checks compare both
  with cargo's own unit graph.
- **Cargo's interface.** `build`, `test`, `bench`, `clippy` and the rest take cargo's flags as
  arguments. Profiles and `[lints]` come from your manifests.
- **Shared crates.** A crate resolved the same way is the same derivation in any workspace.

## Quick start

```nix
{
  inputs.cargo-nix.url = "github:troymoder/cargo-nix";

  outputs = { nixpkgs, cargo-nix, ... }:
    let
      pkgs = nixpkgs.legacyPackages.x86_64-linux;
      cargo = cargo-nix.lib.fromCargoLock {
        src = ./.;
        cargoNix = ./Cargo.nix;
        toolchain.pkgs = pkgs;
      };
    in {
      packages.x86_64-linux = {
        generate = cargo-nix.packages.x86_64-linux.generate;
        server = cargo.build { package = "server"; };
      };
      checks.x86_64-linux.cargo-nix = cargo.cargoNixCheck;
    };
}
```

```sh
nix run .#generate   # writes ./Cargo.nix
git add Cargo.nix    # a flake only sees files git knows
nix build .#server
```

## Limits

- Sources: crates.io, git and path dependencies. Other registries are refused.

## Documentation

This page starts the book in `docs/`. Build it with `nix build .#docs`, which also generates the
reference from the library's doc comments.
