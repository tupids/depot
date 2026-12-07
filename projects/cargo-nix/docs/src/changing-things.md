# Changing things

Everything about a workspace is set through one module system, as in NixOS: the settings, the
toolchain, and changes to single crates. Commands take cargo's flags.

| To change                                                          | Use                                                            |
| ------------------------------------------------------------------ | -------------------------------------------------------------- |
| one crate: flags, sources, inputs, environment, its manifest entry | `crates` in `fromCargoLock`, or `cargo.extend { crates = …; }` |
| the workspace: profile, coverage, pipelining, the toolchain        | `fromCargoLock`, or `cargo.extend { … }`                       |
| what a target's cfg is                                             | `toolchain.targets.<name>.cfg`                                 |
| one call's arguments                                               | `result.override`                                              |
| one call's result derivation                                       | `result.overrideAttrs`                                         |

Every option is in the API reference under [Workspace options](api-reference.md#workspace-options)
and [Crate options](api-reference.md#crate-options).

## `extend`

`fromCargoLock` takes a module, and `cargo.extend` adds another. The result is a new workspace, so
`cargo` itself is unchanged. A module is a set, a function, or `imports` of files:

```nix
debug = cargo.extend { profile = "dev"; };

covered = cargo.extend ({ lib, ... }: {
  coverage = true;
  toolchain.host.rustflags = [ "--cfg" "covered" ];
});

shared = cargo.extend { imports = [ ./ci.nix ./coverage.nix ]; };
```

A function at this level gets `lib`, `config` (the whole merged workspace) and `options`.
`cargo // { … }` has no effect, because the commands were made with the original settings.

## Merging

Definitions from several modules merge by their type, as NixOS options do:

- a list appends, after the crate's own items;
- a set merges, key by key;
- a single value, such as `src` or one `profile` setting, replaces the crate's own;
- two different plain values for one single value are refused.

`lib` controls the rest:

```nix
crates = { target, lib, ... }: {
  ring.default.rustflags = lib.mkForce [ "--cfg" "only_this" ];                   # replace the whole list
  tokio = lib.mkIf (target == "arm") { default.rustflags = [ "--cfg" "neon" ]; };   # only for arm
  serde.default.rustflags = lib.mkBefore [ "--cfg" "first" ];                      # before the others
};
```

The module system lists other modules' items in an order of its own, so use `lib.mkBefore` and
`lib.mkAfter` when order matters between them. To remove one item, `lib.mkForce` over a filtered
list does it, and `base` holds the crate's own values for that:

```nix
crates.app = { base, lib, ... }: {
  default.deps = lib.mkForce (lib.filter (dep: dep.name != "workspace_hack") base.deps);
};
```

## The crates module

`crates` is a module whose options are crate keys: a crate name, which matches every version, or
`name-version` for one. A key naming no package is refused. Each key holds that crate's
[options](api-reference.md#crate-options).

It is evaluated once for each platform a crate is built for, so it can depend on it. These are its
arguments:

| Argument           | Holds                                                                                                                |
| ------------------ | -------------------------------------------------------------------------------------------------------------------- |
| `pkgs`             | the platform's package set, or `null` for a target without one                                                       |
| `toolchain`        | the platform's toolchain: `rustc`, `linker`, `rustflags`, `env`, `host` and the rest                                 |
| `triple`, `target` | the triple, and the target's name, or `"host"`                                                                       |
| `category`         | `"regular"`, `"dev"` for a build with dev-dependencies, or `"host"` for build scripts, proc-macros and what they use |
| `crates`           | every crate as built, by `name-version`, for reading another crate                                                   |
| `base`             | inside a crate's own function: that crate before any change                                                          |
| `name`             | inside a crate's own function: its key                                                                               |
| `lib`, `config`    | from the module system                                                                                               |

Every form is optional, and they mix:

```nix
# A plain set, when nothing depends on the platform.
crates.tokio.default.rustflags = [ "--cfg" "tokio_unstable" ];

# One function for every crate: `pkgs` written once, shared bindings, one mkIf around several.
crates = { pkgs, ... }: {
  openssl-sys.buildScript.run.buildInputs = [ pkgs.openssl ];
  libz-sys.buildScript.run.buildInputs = [ pkgs.zlib ];
};

# A function on one crate, such as a module kept in its own file.
crates = {
  tokio.default.rustflags = [ "--cfg" "tokio_unstable" ];
  ring = import ./crates/ring.nix;   # { base, lib, ... }: { … }
};
```

A function names only the arguments it uses, followed by `...`.

### For each platform

The same crate can be built for the host and for a target in one build, a proc-macro's dependency
for example, so the module is told which:

```nix
crates = { pkgs, toolchain, triple, target, category, lib, ... }: {
  # Each platform with a package set gets its own OpenSSL: aarch64's for the
  # arm target, the host's for the host. pkg-config runs on the host either way.
  openssl-sys.buildScript.run = lib.mkIf (pkgs != null) {
    nativeBuildInputs = [ pkgs.buildPackages.pkg-config ];
    buildInputs = [ pkgs.openssl ];
  };

  # By triple: link OpenSSL statically into musl builds.
  openssl-sys.default.env = lib.optionalAttrs (lib.hasSuffix "-musl" triple) { OPENSSL_STATIC = "1"; };

  # One named target only.
  ring.default.rustflags = lib.optionals (target == "arm") [ "--cfg" "ring_neon" ];

  # Build scripts and proc-macros, and what they use, optimised even in a dev build.
  syn.default.profile = lib.optionalAttrs (category == "host") { opt-level = 3; };

  # From the toolchain itself: its compiler's version, for a crate that embeds it.
  app.default.env.RUSTC_VERSION = toolchain.rustc.version;
};
```

## Common changes

### What each part reaches

A crate's settings are on its targets, named as in `Cargo.toml`, and on `default`, which every
target starts from. They are all on the build graph, and every command that compiles the crate sees
them. Where tests run is not on the build graph, so it is set by the call that runs them.

| Part               | Set with                                                                                      | Reaches                                                                                                  |
| ------------------ | --------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------- |
| every target       | `crates.app.default.*`                                                                        | every compile of app's targets, by `build`, `check`, `clippy`, `doc` and `test`, except its build script |
| one target         | `crates.app.lib.*`, `.bin.<name>.*`, `.test.<name>.*`, `.bench.<name>.*`, `.example.<name>.*` | every compile of that target                                                                             |
| a target as tests  | `crates.app.lib.test.*`, `.bin.<name>.test.*`, `.example.<name>.test.*`                       | that target compiled as unit tests, in any command                                                       |
| doctests           | `crates.app.lib.doctest.*`                                                                    | compiling the lib's doctests                                                                             |
| build script build | `crates.app.buildScript.*`                                                                    | compiling `build.rs`                                                                                     |
| build script run   | `crates.app.buildScript.run.*`                                                                | running it, where it finds the C libraries it links                                                      |
| test run           | `cargo.test { run = …; }`, see [Testing](testing.md#where-tests-run)                          | where that call's tests run                                                                              |

Each takes `env`, `nativeBuildInputs`, `buildInputs` and `overrideAttrs`. `nativeBuildInputs` are
tools for the machine running the build, from `pkgs.buildPackages`, and `buildInputs` are libraries
for the platform being built for, from `pkgs`. An integration test or bench is always compiled as
tests, so its own settings are its test settings.

A target's lists append to `default`'s, its `profile` keeps `default.profile`'s other keys, and
`lib.mkForce` replaces them. A target exists only if the manifest has it, so a misspelled name is
refused. Adding or removing a target is a change to `manifest.targets`.

### A C library for a `-sys` crate

```nix
crates = { pkgs, ... }: {
  openssl-sys.buildScript.run = {
    nativeBuildInputs = [ pkgs.buildPackages.pkg-config ];
    buildInputs = [ pkgs.openssl ];
  };
};
```

The build script finds the library while it runs, and the crate is linked against it from there, as
cargo does.

### Flags and environment for one crate

```nix
crates = {
  tokio.default.rustflags = [ "--cfg" "tokio_unstable" ];
  "ring-0.17.8".default.env.RING_PREGENERATE_ASM = "1";
  serde.default.profile.opt-level = 3;   # one setting, the others kept
  server.bin.cli.profile.opt-level = "s"; # one binary only
};
```

A target's `profile` can differ from the lib's, which `Cargo.toml` has no way to say. rustc refuses
to link a library built with `panic = "abort"` into a target that unwinds, as the Rust Reference's
[prohibited linkage](https://doc.rust-lang.org/reference/linkage.html#prohibited-linkage-and-unwinding)
rule requires, so that mix fails the build.

Under `test`, settings reach only that target compiled as tests, whichever command compiles it, so
`cargo.clippy { allTargets = true; }` sees them too. An integration test takes them directly:

```nix
crates = { pkgs, ... }: {
  app.lib.test.buildInputs = [ pkgs.sqlite ];        # linked by the lib's unit tests
  app.test.api.env.FIXTURES = "${./fixtures}";        # read with env! by tests/api.rs
  app.lib.doctest.env.EXAMPLES = "${./examples}";     # read by its doctests
};
```

### Another crate

`crates` is every crate as built, after every change:

```nix
crates = { crates, ... }: {
  app.default.env.SCHEMA_DIR = "${crates."schema-0.1.0".src}/schemas";
};
```

A crate that reads itself through `crates` loops forever, and Nix stops with
`infinite recursion encountered`. `--show-trace` names the options involved.

### Anything else

`overrideAttrs` is given to the derivation's own `overrideAttrs`, in every part. This skips a build
script's run and states what it would have printed:

```nix
crates = { pkgs, ... }: {
  libz-sys.buildScript.run.overrideAttrs = previous: {
    buildPhase = ''
      mkdir -p $out/out-dir
      echo cargo:rustc-link-lib=z > $out/output
      echo cargo:rustc-link-search=native=${pkgs.zlib}/lib >> $out/output
    '';
  };
};
```

## Manifests

`manifest` changes a package's entry in `Cargo.nix` before features are resolved, so it is how to
change what features bring in. Its lists and sets merge like the rest:

```nix
crates = { lib, ... }: {
  # cargo-hakari's workspace-hack without its dependencies, which undoes the
  # feature unification it adds.
  workspace-hack.manifest.dependencies = lib.mkForce [ ];

  # A feature that turns others on.
  server.manifest.features.full = [ "tls" "metrics" ];

  # dep without its default features.
  dep.manifest.features.default = lib.mkForce [ ];
};
```

Inside a crate's function, `package` is the entry before any change, for editing one item:

```nix
crates.app = { package, lib, ... }: {
  manifest.dependencies = lib.mkForce (map
    (dependency: if dependency.name == "serde" then dependency // { features = [ "derive" ]; } else dependency)
    package.dependencies);
};
```

`name`, `version` and `source` identify the package and cannot be changed. Manifests are read for
the platform a workspace builds for, before any crate exists, so `pkgs`, `target` and `triple` work
there, and `category`, `crates` and `base` are refused.

## Files in a crate's build

A member is built from its Rust files alone: the `.rs` files and manifests in its directory,
`build.rs` included, without `target/`, `.git`, or any subdirectory with a `Cargo.toml` of its own,
which is another package. Editing anything else, such as its README, rebuilds nothing.

Each target is then compiled from its own region of those files:

- the directory holding a target's entry point is that target's, and the lib's when several entry
  points share it, as `src/main.rs` does with `src/lib.rs`;
- a file belongs to the deepest such directory holding it, so `src/bin/tool/` is the `tool` binary's
  even inside the lib's `src/`;
- no target sees another target's entry point;
- files no target owns, such as `Cargo.toml` and other files at the crate's root, are seen by every
  target.

A binary links the lib, so it never sees the lib's files, and editing a binary does not rebuild the
lib. Tests run from a directory holding every target's files.

### Adding files

A crate that reads another file while it builds names it in the `src` of the target that reads it,
which adds to that target's region:

- files the code reads at compile time, with `include_str!`, `include_bytes!` or a macro such as
  sqlx's `migrate!`;
- files the build script reads, such as the `.proto` files `tonic-build` compiles. The paths it
  prints in `cargo::rerun-if-changed` are a good list of them.

```nix
crates.server = { config, ... }: {
  lib.src = ./crates/server/migrations;            # sqlx::migrate!()
  bin.server.src = ./crates/server/templates;      # include_str!("../templates/index.html")
  buildScript.src = ./crates/server/proto;         # tonic_build::compile_protos("proto/api.proto")
  bin.admin.src = config.lib.src;                  # another target's files
};
```

A target's `src` takes a path, a file set or a `cleanSourceWith` source, and each definition is
added with `lib.fileset.union`. `lib.mkForce` replaces the region. The build script runs in the
crate's directory, as under cargo, so a file left out fails the build where it is read, with
`No such file or directory`.

The crate's `src` replaces its files for every target. A source rooted at the crate's directory,
such as `cargo-nix.lib.cleanRustSource ./crates/server`, is copied from there. A source produced by
a build, such as a derivation's output, is used whole by every target, since splitting it would
build it while Nix evaluates. The change reaches every call that builds `server`, including one that
builds it as another member's dependency, so a command's own `src` argument only names a member.

A package from crates.io or git takes a `src` too, such as a copy of the crate that another project
of yours publishes. Cargo.lock stays on the release, so cargo builds the same thing elsewhere:

```nix
crates.openapiv3_1.src = openapiv3_1-project.src;
```

Cargo.nix keeps the dependencies and features of the release Cargo.lock names, so the copy has to be
that release. A copy whose `Cargo.toml` has another version fails to evaluate, and says to publish
it and update Cargo.lock.

## Files outside a crate

A crate whose code or build script reads `../../proto` gets a file set holding its directory and
what it reads. It is copied as laid out in the workspace, so the path resolves, and only that crate
rebuilds when those files change:

```nix
crates.api.src = lib.fileset.unions [
  (lib.fileset.fromSource (cargo-nix.lib.cleanRustSource ./crates/api))
  ./proto
];
```

Files outside the crate's directory are seen by every target.

## Results

A command's result changes like a nixpkgs package. `override` runs the same command with some
arguments changed, and `overrideAttrs` changes the result's own derivation, the one that gathers the
units, without reaching the crates' compiles:

```nix
server = cargo.build { package = "server"; };
server.override { features = [ "tls" ]; }
server.overrideAttrs (previous: { meta = previous.meta // { mainProgram = "api"; }; })
```

Settings change through `cargo.extend`, and `override` refuses them.
