# Toolchains

A toolchain is the compiler and every platform your workspace builds for: the `host`, which is the
machine running the build, and the targets you name. It is the workspace's `toolchain` option. The
workspace's commands build for the host, and `cargo.toolchain.<name>` is the same workspace building
for a target.

```nix
cargo = cargo-nix.lib.fromCargoLock {
  src = ./.;
  cargoNix = ./Cargo.nix;
  toolchain = {
    inherit pkgs;
    targets = {
      arm = {
        triple = "aarch64-unknown-linux-gnu";
        pkgs = pkgs.pkgsCross.aarch64-multiplatform;
      };
      wasm.triple = "wasm32-unknown-unknown";
    };
  };
};

cargo.build { package = "server"; }                 # for this machine
cargo.toolchain.arm.build { package = "server"; }   # for aarch64
cargo.toolchain.wasm.build { package = "web"; }     # for the browser
```

`cargo.toolchain.<name>` has every command and method of the workspace. `extend` on it adds the
module to the whole workspace and returns the same target. To build every target at once:

```nix
builtins.mapAttrs (_: target: target.build {package = "server";}) cargo.toolchain
```

The toolchain is a module like the rest, so several workspaces can share one, `toolchain = import
./toolchain.nix;`, and `cargo.extend { toolchain = …; }` adds to it. Every option is under
[Workspace options](api-reference.md#workspace-options), as `toolchain.*`.

## The compiler

Build scripts and proc-macros run on the host, so the host's settings apply to them for every
target: `host.rustflags`, `host.linker` and `host.env` reach a cross build's build scripts too, and
a target's own settings reach only its own crates. Cargo with `--target` keeps `RUSTFLAGS` off build
scripts, because it has one `RUSTFLAGS` for everything. A target with the host's triple and the same
settings as the host builds the same derivations as the host.

Without a compiler named, each target uses nixpkgs' rustc for its `pkgs`: the normal one on the
host, and a cross-built rustc, with std for the target, for a target with its own `pkgs`.

`rustToolchain` builds with an official Rust release instead, the one a `rust-toolchain.toml` names.
Every target shares its compiler, so build scripts and proc-macros are compiled once for all of
them. Each derivation gets a toolchain with only what it uses: rustc and the std of the platform it
compiles for, with rustdoc for docs and doctests, clippy for `clippy`, and llvm-tools for a coverage
report. Adding a component or a target to the file rebuilds nothing that does not use it, and two
workspaces on the same release share their compiles.

```nix
toolchain = {
  inherit pkgs;
  # It lists the targets, `clippy`, and `llvm-tools` for coverage.
  rustToolchain = ./rust-toolchain.toml;
  targets = {
    arm = {
      triple = "aarch64-unknown-linux-gnu";
      pkgs = pkgs.pkgsCross.aarch64-multiplatform;
    };
    # The release links wasm with its own rust-lld.
    wasm.triple = "wasm32-unknown-unknown";
  };
};

cargo = cargo-nix.lib.fromCargoLock { src = ./.; cargoNix = ./Cargo.nix; inherit toolchain; };
```

The file's `components`, with those of its `profile`, and its `targets` are all the builds may use.
A build that needs another, such as `clippy` without the `clippy` component, fails to evaluate and
says what to add. The release comes from [rust-overlay](https://github.com/oxalica/rust-overlay)'s
list of official builds, as pinned with cargo-nix, so a release newer than that pin is not there
yet.

`cargo-nix.lib.rustToolchain` reads the same file for a dev shell, whose `full` is a toolchain with
everything the file lists:

```nix
devShells.default = pkgs.mkShell {
  packages = [
    (cargo-nix.lib.rustToolchain { inherit pkgs; toolchain = ./rust-toolchain.toml; }).full
  ];
};
```

`rustc` takes any other compiler package, such as a bundle with rustc, clippy-driver, rustdoc and
the std of every target in one.

A toolchain has one compiler. To also check your minimum supported Rust, or to use nightly for some
builds, extend the workspace with another one. `rustToolchain` also takes the file's `[toolchain]`
table as a set:

```nix
msrv = cargo.extend ({ lib, ... }: {
  toolchain.rustToolchain = lib.mkForce { channel = "1.75.0"; };
});

checks.msrv = msrv.test { workspace = true; };
```

## Targets

A target's `pkgs` is the package set for that platform. It supplies the C linker, the C compiler
that build scripts use, and the C libraries the crates module adds. It does not have to be a
`pkgsCross.*`: any package set whose host platform is the target works.

A target without `pkgs` gets no C toolchain at all. That suits wasm, or pure Rust with a `linker`
you give it. The crates module is given `pkgs = null` for it, so a `-sys` crate needs `pkgs`. A
target whose triple is the host's gets the host's `pkgs` unless it sets its own.

### A target that is the host on some machines

A flake built on several systems can name one target that cross compiles on x86_64 and is the host
on aarch64. `config.host.triple` says which machine the toolchain is evaluated on:

```nix
toolchain = { config, lib, ... }: let
  cross = config.host.triple != "aarch64-unknown-linux-gnu";
  arm = pkgs.pkgsCross.aarch64-multiplatform;
in {
  inherit pkgs;
  targets.arm = {
    triple = "aarch64-unknown-linux-gnu";
    pkgs = lib.mkIf cross arm;
    runner = lib.mkIf cross (arm.stdenv.hostPlatform.emulator pkgs);
  };
};
```

A target takes only `pkgs` from the host, so with different settings `cargo.toolchain.arm.build` and
`cargo.build` still differ on an aarch64 machine. To take the host's settings too when they are the
same machine:

```nix
targets.arm = lib.mkMerge [
  { triple = "aarch64-unknown-linux-gnu"; }
  (lib.mkIf (!cross) { inherit (config.host) rustflags rustdocflags env linker; })
  (lib.mkIf cross {
    pkgs = arm;
    runner = arm.stdenv.hostPlatform.emulator pkgs;
  })
];
```

With the same settings, every unit is the same derivation as the host's, so nothing builds twice.

### Running tests

Testing for a target the host cannot run needs a `runner`, which runs each test executable, as
cargo's `target.<triple>.runner` does. Without one, `test` is refused.

```nix
arm = {
  triple = "aarch64-unknown-linux-gnu";
  pkgs = pkgs.pkgsCross.aarch64-multiplatform;
  runner = pkgs.pkgsCross.aarch64-multiplatform.stdenv.hostPlatform.emulator pkgs;
};
```

A proc-macro's own tests always run on the host.

### Settings for each platform

The host and every target have their own settings, such as `linker`, `runner` and `rustflags`,
listed under [Workspace options](api-reference.md#workspace-options). Nothing passes between them,
so each says what it wants. The host's go in `host`, and a target's beside its `triple` and `pkgs`:

```nix
toolchain = {
  inherit pkgs;
  host.rustflags = [ "-Ctarget-cpu=native" ];
  targets.arm = {
    triple = "aarch64-unknown-linux-gnu";
    pkgs = pkgs.pkgsCross.aarch64-multiplatform;
    rustflags = [ "-Ctarget-cpu=neoverse-n1" ];
  };
};
```

What is one thing for the whole toolchain stays at the top: the compiler, `cargoConfig` and std's
source.

## Building std

The host or a target can build the standard library from rustc's `rust-src` instead of using the
prebuilt one, as cargo's `-Zbuild-std` does. That suits a target with no prebuilt std, or std
rebuilt with your profile: `panic = "abort"` all the way down, LTO with your code, or `opt-level =
"z"`.

```nix
toolchain = {
  inherit pkgs;
  # The file lists the rust-src component. nixpkgs' rustc has std's source already.
  rustToolchain = ./rust-toolchain.toml;
  stdCargoNix = ./Cargo.rust-src.nix;
  host.buildStd = true;   # std and panic_abort, as -Zbuild-std
  targets = {
    board = {
      triple = "thumbv7em-none-eabihf";
      buildStd = {
        crates = [ "core" "alloc" ];   # as -Zbuild-std=core,alloc
        features = [ "compiler-builtins-mem" ];
      };
    };
  };
};

cargo = cargo-nix.lib.fromCargoLock { src = ./.; cargoNix = ./Cargo.nix; inherit toolchain; };

# std is built with the profile of the call, here a [profile.min-size] of yours.
packages.${system}.server-small = cargo.build {
  package = "server";
  profile = "min-size";
};
```

std's source is a cargo workspace with its own lockfile, so it is built like yours: each of its
crates is its own derivation, cached per target, profile and features.

### `Cargo.rust-src.nix`

std's dependency graph is a `Cargo.nix` like your own, and the toolchain needs it as `stdCargoNix`
once a target builds std. Write it with the workspace's `generateStd`, and check it in:

```nix
# in packages.${system}
generate-std = cargo.generateStd;

# in checks.${system}, failing after a Rust update until it is written again
std-cargo-nix = cargo.stdCargoNixCheck;
```

```sh
nix run .#generate-std
git add Cargo.rust-src.nix
```

To generate it during evaluation instead, through import from derivation, set `stdCargoNix =
cargo-nix.lib.generateCargoNix;`.

## Cargo configuration

`cargoConfig` takes a `.cargo/config.toml`. These apply as in cargo, for each target:

- rustflags from `[target.<triple>]` and every `[target.'cfg(…)']` table that holds, or from
  `[build]` when those have none
- `[build] rustdocflags`
- `[env]`

Any other setting is refused, so nothing that would change a cargo build is ignored in silence. To
leave settings out, name their TOML key paths in `cargoConfigIgnore`. A path covers everything below
it, and `*` stands for any one key. An ignored setting is left out even when cargo-nix would apply
it, so `"build"` drops `[build] rustflags` too, for a config meant only for local cargo:

```nix
toolchain = {
  inherit pkgs;
  cargoConfig = ./.cargo/config.toml;
  cargoConfigIgnore = [
    "alias"             # the whole [alias] table
    "target.*.linker"   # every target's linker
    "env.ASSETS"        # one relative [env] variable
    "build"             # the whole [build] table, rustflags included
  ];
};
```

A key that holds a `.` or is a literal `*` is written with a backslash: `\.` and `\*`, and `\\` for
a backslash. In Nix that doubles, as in `"target.wasm32-wasip0\\.2"`. The refusal message writes the
path escaped, ready to copy. An ignored path that matches no setting is refused too, so a misspelled
one is caught. The settings people most often have, and what to do instead:

- `target.<triple>.linker`, `target.<triple>.runner`: programs outside Nix. Give them to the target
  in the toolchain.
- `build.target`: targets are chosen with `cargo.toolchain.<name>`.
- `profile`: profiles come from the workspace's `Cargo.toml`.
- `env.<NAME>` with `relative = true`: the path points into the source tree, which a build cannot
  see. Set the variable for the crates that need it, with `crates.<name>.default.env`, together with
  the files it names.

## Platform-specific dependencies

`[target.'cfg(…)'.dependencies]` tables are matched against rustc's own cfg values for the triple,
each platform's `cfg`. It defaults to the triple's entry in `cargo-nix.lib.targets`, which holds
what nixpkgs' rustc prints for every triple it knows. rustc never sees `cfg`: cargo-nix only uses it
to choose dependencies and configuration tables, and for build scripts' `CARGO_CFG_*`. It has to
agree with the rustc that compiles, or dependencies are picked for a platform rustc is not building
for.

- `--cfg` and `-C target-feature` in a platform's rustflags change it, as for cargo.
- `-C target-cpu` warns, since only rustc knows a CPU's features. Features a feature implies, such
  as `avx` for `+avx2`, are not added either.
- A triple the table lacks is refused until its `cfg` is set.

Set `cfg` for a triple the table lacks, or for a rustc whose output differs from nixpkgs'. It is a
whole value, never merged, since a partial set would be one rustc does not print:

```nix
toolchain.targets.custom = {
  triple = "x86_64-custom-linux-gnu";
  cfg = let
    printed = cargo-nix.lib.targets.x86_64-unknown-linux-gnu;
  in printed // { names = printed.names ++ [ "custom_platform" ]; };
};
```

Or ask the compiler itself with `cargo-nix.lib.rustcCfg`, which runs `rustc --print cfg` in a
derivation and reads it during evaluation, through import from derivation:

```nix
toolchain.targets.custom = {
  triple = "x86_64-custom-linux-gnu";
  cfg = cargo-nix.lib.rustcCfg {
    inherit pkgs rustc;
    triple = "x86_64-custom-linux-gnu";
  };
};
```

## WebAssembly

A browser target needs only its triple. nixpkgs' rustc ships the standard library for
`wasm32-unknown-unknown`, and the library links it with lld's `wasm-ld`, so the target takes no
`pkgs`:

```nix
toolchain = {
  inherit pkgs;
  targets.wasm.triple = "wasm32-unknown-unknown";
};
```

With `rustToolchain`, list the target in the file, and the release links it with its own rust-lld:

```toml
[toolchain]
channel = "1.100.0"
targets = ["wasm32-unknown-unknown"]
```

```nix
web = cargo.toolchain.wasm.build { package = "web"; };
```

Executables are named `name.wasm`, as with cargo, so `web` holds `bin/web.wasm` and `lib.getExe web`
points at it.

### wasm-bindgen

A `.wasm` that uses the `wasm-bindgen` crate is finished by the `wasm-bindgen` program, which writes
the JavaScript glue. The program only accepts a module made by the same release of the crate, so
take its version from `Cargo.lock`, read through `cargo.data`:

```nix
let
  version =
    (lib.findFirst (package: package.name == "wasm-bindgen") null
      (lib.attrValues cargo.data.packages)).version;
  wasm-bindgen-cli = pkgs."wasm-bindgen-cli_${lib.replaceStrings ["."] ["_"] version}";
in
  pkgs.runCommand "web" {nativeBuildInputs = [wasm-bindgen-cli];} ''
    wasm-bindgen --target web --out-dir $out ${lib.getExe web}
  ''
```

`$out` then holds `web_bg.wasm` and `web.js`, ready for a page to load. Evaluation fails if nixpkgs
has no `wasm-bindgen-cli` for that release. nixpkgs keeps a few of them as `wasm-bindgen-cli_0_2_*`.
For another one, build it with nixpkgs' `buildWasmBindgenCli`, as nixpkgs' own packages do. Evaluate
once with `lib.fakeHash` and copy each hash from the error:

```nix
wasm-bindgen-cli = pkgs.buildWasmBindgenCli rec {
  src = pkgs.fetchCrate {
    pname = "wasm-bindgen-cli";
    inherit version;
    hash = lib.fakeHash;
  };
  cargoDeps = pkgs.rustPlatform.fetchCargoVendor {
    inherit src;
    inherit (src) pname version;
    hash = lib.fakeHash;
  };
};
```
