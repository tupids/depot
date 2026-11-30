# Common tasks

Each recipe is a piece of your own `flake.nix`. They assume the setup from
[Getting started](getting-started.md): `pkgs` and `cargo` in scope, and `packages.${system} = { … }`
and `checks.${system} = { … }` blocks to add entries to.

Add entries inside those blocks rather than writing `packages.${system}.server = …` beside them. Nix
cannot merge two attributes whose path repeats a `${…}` key, and fails with
`dynamic attribute already defined`.

## Run a binary with `nix run`

```nix
# in packages.${system}
server = cargo.build { package = "server"; };
```

```sh
nix run .#server -- --port 8080
```

`nix run` starts the binary `cargo run` would: the package's `default-run`, or its only binary. With
several binaries and no `default-run`, set `default-run` in its `Cargo.toml`, or pick one for Nix
alone:

```nix
server = cargo.build {
  package = "server";
  meta.mainProgram = "admin";
};
```

## Only some binaries, with features

```nix
cargo.build {
  package = "server";
  bins = [ "server" "migrate" ];
  features = [ "tls" "postgres" ];
}
```

The arguments follow cargo's flags: this is
`cargo build -p server --bin server --bin migrate --features tls,postgres`. See
[Commands](commands.md) for every flag.

## Build the whole workspace

```nix
# in packages.${system}
default = cargo.build { workspace = true; };
```

This is `cargo build --workspace`. `nix build` then builds every member, with their binaries in one
`bin/`.

## Several systems

```nix
outputs =
  { nixpkgs, cargo-nix, ... }:
  let
    forAllSystems = nixpkgs.lib.genAttrs [ "x86_64-linux" "aarch64-linux" "aarch64-darwin" ];
    workspaceFor =
      system:
      cargo-nix.lib.fromCargoLock {
        src = ./.;
        cargoNix = ./Cargo.nix;
        toolchain.pkgs = nixpkgs.legacyPackages.${system};
      };
  in
  {
    packages = forAllSystems (system: {
      default = (workspaceFor system).build { package = "server"; };
    });
  };
```

## A development shell with the generator

```nix
devShells.${system}.default = pkgs.mkShell {
  packages = [
    pkgs.cargo
    pkgs.rustc
    cargo-nix.packages.${system}.generate
  ];
};
```

Inside it, `cargo-nix-generate` rewrites `Cargo.nix`, the same as `nix run .#generate`.

## A toolchain from `rust-toolchain.toml`

Use [rust-overlay](https://github.com/oxalica/rust-overlay) for an exact Rust release instead of the
one in nixpkgs.

```nix
inputs.rust-overlay = {
  url = "github:oxalica/rust-overlay";
  inputs.nixpkgs.follows = "nixpkgs";
};
```

```nix
pkgs = import nixpkgs {
  inherit system;
  overlays = [ rust-overlay.overlays.default ];
};

cargo = cargo-nix.lib.fromCargoLock {
  src = ./.;
  cargoNix = ./Cargo.nix;
  toolchain = {
    inherit pkgs;
    rustc = pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;
  };
};
```

The toolchain file must list every target you cross compile to, and `llvm-tools` if you collect
coverage. Every target then shares this compiler, so build scripts and proc-macros are compiled once
for all of them.

## Release, debug and custom profiles

Commands use `release` unless told otherwise. Profiles come from your `Cargo.toml`.

```nix
cargo.build { package = "server"; profile = "dev"; }      # cargo build
cargo.build { package = "server"; profile = "profiling"; } # a [profile.profiling] of yours
```

To change the default for every command, set it on the workspace:
`cargo-nix.lib.fromCargoLock { …; profile = "dev"; }`.

## A dependency that needs a C library

Crates such as `openssl-sys` find their library with `pkg-config` in a build script. Give that build
script the tools and libraries:

```nix
cargo = cargo-nix.lib.fromCargoLock {
  src = ./.;
  cargoNix = ./Cargo.nix;
  toolchain.pkgs = pkgs;
  crates = { pkgs, ... }: {
    openssl-sys.buildScript.run = {
      nativeBuildInputs = [ pkgs.buildPackages.pkg-config ];
      buildInputs = [ pkgs.openssl ];
    };
  };
};
```

The `pkgs` given to `crates` is the package set for the platform the crate is compiled for, so the
same change works for every target with a `pkgs`. See [Changing things](changing-things.md).

## Cross compile

Name the targets in the toolchain, then build with `cargo.toolchain.<name>`:

```nix
cargo = cargo-nix.lib.fromCargoLock {
  src = ./.;
  cargoNix = ./Cargo.nix;
  toolchain = { config, lib, ... }: let
    # On an aarch64 machine, arm is the host's own triple.
    cross = config.host.triple != "aarch64-unknown-linux-gnu";
    arm = pkgs.pkgsCross.aarch64-multiplatform;
  in {
    inherit pkgs;
    targets = {
      arm = {
        triple = "aarch64-unknown-linux-gnu";
        # The host's package set by default when the triple is the host's.
        pkgs = lib.mkIf cross arm;
        # Runs the tests of an arm build under qemu, where they cannot run natively.
        runner = lib.mkIf cross (arm.stdenv.hostPlatform.emulator pkgs);
      };
      static = {
        triple = "x86_64-unknown-linux-musl";
        pkgs = pkgs.pkgsCross.musl64;
      };
    };
  };
};

# in packages.${system}
server-arm = cargo.toolchain.arm.build { package = "server"; };
server-static = cargo.toolchain.static.build { package = "server"; };

# in checks.${system}
tests-arm = cargo.toolchain.arm.test { workspace = true; };
```

Build scripts and proc-macros still run on your machine. See [Toolchains](toolchains.md#targets) for
what a target's `pkgs` provides.

## WebAssembly

```nix
cargo = cargo-nix.lib.fromCargoLock {
  src = ./.;
  cargoNix = ./Cargo.nix;
  toolchain = {
    inherit pkgs;
    # No pkgs: wasm needs no C toolchain.
    targets.wasm.triple = "wasm32-unknown-unknown";
  };
};

# in packages.${system}
web = cargo.toolchain.wasm.build { package = "web"; };
```

The result holds `bin/web.wasm`, as cargo names it.

## A Docker image

```nix
# in packages.${system}
image = pkgs.dockerTools.buildLayeredImage {
  name = "server";
  contents = [ (cargo.build { package = "server"; }) ];
  config.Cmd = [ "/bin/server" ];
};
```

```sh
nix build .#image && docker load < result
```

## Tests in CI with JUnit and coverage

`nextest` runs the tests under [cargo-nextest](https://nexte.st). With `junit = true`, its `.report`
always builds, so CI can upload the report even when a test fails, and the check itself still fails.

```nix
# in checks.${system}
tests = (cargo.extend { coverage = true; }).nextest {
  workspace = true;
  junit = true;
};
```

```sh
nix build .#checks.x86_64-linux.tests.report -o report       # report/junit.xml, never fails
nix build .#checks.x86_64-linux.tests.coverage -o coverage   # coverage/lcov.info
nix build .#checks.x86_64-linux.tests                         # fails if a test failed
```

The tests run once: the last two reuse the report. See [Testing](testing.md).

## API documentation

```nix
# in packages.${system}
docs = cargo.doc { workspace = true; noDeps = true; };
```

The result is what `cargo doc` leaves in `target/doc`. Its crate directories are links into the
store, so copy it with `cp -rL result public` before publishing.

## A build script that reads files outside its crate

When a member's build script or `include_str!` reads `../../proto`, give the crate a file set
holding its directory and what it reads. It is copied as laid out in the workspace, so the path
resolves:

```nix
cargo.extend {
  crates.api.src = pkgs.lib.fileset.unions [
    (pkgs.lib.fileset.fromSource (cargo-nix.lib.cleanRustSource ./crates/api))
    ./proto
  ];
}
```

A file inside the crate is added to the `src` of the target that reads it. See
[Files in a crate's build](changing-things.md#files-in-a-crates-build).
