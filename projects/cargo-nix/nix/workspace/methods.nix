/**
A workspace is what `fromCargoLock` returns. Besides the
commands, it has these.
*/
{
  lib,
  cargo-nix,
  # Cargo.nix, read.
  cargoData,
  generation,
  settings,
  rebuild,
  extendWith,
  resolved,
  platform,
  config,
  targetName,
}: let
  inherit (import ./arguments.nix {inherit lib;}) selectionArguments;

  vendor = import ../vendor {inherit lib;};

  # Runs the generator's `--check` against a checked-in file. It compares
  # parsed forms with nix-instantiate, so formatting does not count.
  isCurrent = name: src: checked: message: locks: let
    inherit (settings.toolchain.host) host;
  in
    host.pkgs.runCommand name {
      nativeBuildInputs = [host.pkgs.nix];
      metadata = cargo-nix.cargoMetadata {
        inherit (host) pkgs;
        inherit src;
      };
      gitLocks = builtins.toJSON locks;
      passAsFile = ["gitLocks"];
    } ''
      export NIX_STATE_DIR=$TMPDIR/state HOME=$TMPDIR
      cp ${checked} Cargo.nix
      if ! ${cargo-nix.generatorFor settings.toolchain}/bin/cargo-nix --metadata $metadata --git-locks "$gitLocksPath" --output Cargo.nix --check; then
        echo ${lib.escapeShellArg message} >&2
        exit 1
      fi

      touch $out
    '';
in {
  /**
  Everything in `Cargo.nix`, available during evaluation with nothing
  built: `members` maps member names to package keys, and `packages` holds
  each package's name, version, features, targets and dependencies.

  # Example

  ```nix
  cargo.data.members
  => { cli = "cli-0.1.0"; server = "server-0.1.0"; }

  cargo.data.packages."server-0.1.0".features
  => { default = [ "tls" ]; tls = [ "dep:rustls" ]; }

  # A package of your flake for every workspace member.
  packages.${system} = lib.mapAttrs (name: _: cargo.build { package = name; }) cargo.data.members;
  ```
  */
  data = cargoData;

  /**
  The same workspace building for each target of its toolchain, by the names
  given in the toolchain's `targets`. The workspace itself builds for
  the host. Each has every command and method. `extend` on one adds the
  module to the whole workspace and returns the same target of it.

  # Example

  ```nix
  # With toolchain.targets.arm = { triple = "aarch64-unknown-linux-gnu"; … };
  packages.${system} = {
    server = cargo.build { package = "server"; };                # this machine
    server-arm = cargo.toolchain.arm.build { package = "server"; };
  };

  # The tests of every target, as checks named after them.
  checks.${system} = builtins.mapAttrs (_: target: target.test { workspace = true; }) cargo.toolchain;
  ```
  */
  toolchain = lib.mapAttrs (name: _: rebuild {targetName = name;}) settings.toolchain.targets;

  /**
  The same workspace with a module added, as `fromCargoLock` takes one: a set,
  a function of `{ lib, config, ... }`, or `imports` of files. Its
  definitions merge with the workspace's, so lists append and
  `lib.mkForce` replaces. Setting an attribute with `//` has no effect,
  because the commands were made with the original settings.

  # Example

  ```nix
  debug = cargo.extend {
    profile = lib.mkForce "dev";
    crates.tokio.default.rustflags = [ "--cfg" "tokio_unstable" ];
  };

  packages.${system}.server-debug = debug.build { package = "server"; };
  ```
  */
  extend = module: let
    extended = extendWith module;
  in
    if targetName == null
    then extended
    else extended.toolchain.${targetName};

  /**
  The workspace's options after every module, as `fromCargoLock` and
  `extend` set them.
  */
  inherit config;

  /**
  The platform this workspace builds for: its triple, rustflags, linker,
  env, cfg and the rest, as the toolchain made them. `cargo.platform.host` is
  the platform that compiles its build scripts and proc-macros.
  */
  inherit platform;

  /**
  A flake check that fails, with a diff, when the checked-in `cargoNix` is
  not what the generator writes for `src`. It only reads the manifests and
  the lockfile, so editing code does not rerun it.

  # Example

  ```nix
  cargo = cargo-nix.lib.fromCargoLock {
    src = ./.;
    cargoNix = ./Cargo.nix;
    toolchain.pkgs = pkgs;
  };

  # Fails `nix flake check` when Cargo.nix needs regenerating.
  checks.${system}.cargo-nix = cargo.cargoNixCheck;
  ```
  */
  cargoNixCheck = let
    inherit (generation) src cargoNix;
  in
    assert lib.assertMsg (!generation.generated)
    "cargo-nix: cargoNixCheck compares a checked-in Cargo.nix, and this workspace generates its Cargo.nix with generateCargoNix, which is always current.";
      isCurrent "cargo-nix-is-current" src cargoNix "Cargo.nix is out of date. Regenerate it with: nix run github:troymoder/cargo-nix#generate"
      (vendor {
        inherit (settings.toolchain.host.host) pkgs;
        lockFile = src + "/Cargo.lock";
      }).gitLocks;

  /**
  A program that writes `Cargo.rust-src.nix` in the current directory: the
  Cargo.nix of the standard library in the toolchain's rust-src, for
  `stdCargoNix`. It runs the generator with the toolchain's own cargo, and
  passes arguments on, so `--check` writes nothing and fails when the file
  is stale. Run it again after changing the Rust release.

  # Example

  ```nix
  packages.${system}.generate-std = cargo.generateStd;
  ```

  ```sh
  nix run .#generate-std
  git add Cargo.rust-src.nix
  ```
  */
  generateStd = let
    inherit (settings.toolchain.host) host;
  in
    host.pkgs.writeShellApplication {
      name = "cargo-nix-generate-std";
      runtimeInputs = [
        host.rustc
        host.pkgs.cargo
      ];
      # std's manifest uses a cargo feature stable cargo only reads when
      # bootstrapping.
      text = ''
        export RUSTC_BOOTSTRAP=1
        exec ${cargo-nix.generatorFor settings.toolchain}/bin/cargo-nix \
          --manifest-path ${settings.toolchain.rustSrc}/Cargo.toml \
          --output Cargo.rust-src.nix "$@"
      '';
    };

  /**
  A flake check that fails, with a diff, when the toolchain's checked-in
  `stdCargoNix` is not what the generator writes for its rust-src, as after
  a Rust update.

  # Example

  ```nix
  checks.${system}.std-cargo-nix = cargo.stdCargoNixCheck;
  ```
  */
  stdCargoNixCheck = let
    inherit (settings.toolchain) stdCargoNix rustSrc;
  in
    assert lib.assertMsg (stdCargoNix != null && !lib.isFunction stdCargoNix)
    "cargo-nix: stdCargoNixCheck compares a checked-in stdCargoNix, and this toolchain has none.";
      isCurrent "std-cargo-nix-is-current" rustSrc stdCargoNix "The checked-in std Cargo.nix is out of date. Regenerate it with the workspace's generateStd." [];

  /**
  The root crate of a call, or a list of them when several packages are
  selected. Each has `.transitive`, every crate it links.

  It takes the arguments commands take to choose packages, targets and
  features, listed under [Commands](#commands): `package`, `packages`,
  `workspace`, `exclude`, `src`, the target flags, `features`,
  `noDefaultFeatures`, `allFeatures` and `profile`. Anything else is
  refused.

  # Example

  ```nix
  server = cargo.crates { package = "server"; features = [ "tls" ]; };

  server.features
  => [ "default" "tls" ]

  # Every crate it links, by name and version.
  builtins.attrNames server.transitive
  => [ "rustls-0.23.12" "tokio-1.40.0" … ]
  ```
  */
  crates = args: let
    inherit (resolved (selectionArguments "crates" args) "build") crates;
  in
    if lib.length crates == 1
    then lib.head crates
    else crates;

  /**
  The features the resolver gives every package a call builds, by
  `target` and `host`, as cargo's unit graph lists them.

  It takes the arguments commands take to choose packages, targets and
  features, listed under [Commands](#commands): `package`, `packages`,
  `workspace`, `exclude`, `src`, the target flags, `features`,
  `noDefaultFeatures`, `allFeatures` and `profile`. Anything else is
  refused.

  # Example

  ```nix
  resolution = cargo.resolve { package = "server"; features = [ "tls" ]; };

  # tokio's features in the server's build, as cargo would give them.
  resolution.target."tokio-1.40.0"
  => [ "default" "macros" "rt-multi-thread" ]

  # Build scripts, proc-macros and what they use, compiled for this machine.
  resolution.host."proc-macro2-1.0.86"
  => [ "default" "proc-macro" ]
  ```
  */
  resolve = args: let
    inherit (resolved (selectionArguments "resolve" args) "build") resolution;

    # Only what the selected packages reach from the side they are built
    # for, as cargo's unit graph lists it. A proc-macro is also resolved
    # for the target, and a selected package's dev-dependencies count on
    # every side it appears on. Both change features but build nothing
    # more, so dev-dependencies are followed only from the selection.
    built = builtins.genericClosure {
      startSet =
        lib.mapAttrsToList (pkg: cat: {
          key = "${cat}|${pkg}";
          inherit pkg cat;
          selected = true;
        })
        resolution.rootCategories;
      operator = node:
        map
        (dependency: {
          key = "${dependency.category}|${dependency.package}";
          pkg = dependency.package;
          cat = dependency.category;
          selected = false;
        })
        (
          lib.filter (
            dependency: node.selected || (dependency.kind or "normal") != "dev"
          )
          resolution.${node.cat}.${node.pkg}.dependencies
        );
    };
  in
    lib.genAttrs ["target" "host"] (
      category:
        lib.listToAttrs (
          map (node: lib.nameValuePair node.pkg resolution.${category}.${node.pkg}.features) (
            lib.filter (node: node.cat == category) built
          )
        )
    );
}
