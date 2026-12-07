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
  inherit (import ../crate/names.nix {inherit lib;}) libTarget;
  compileEnv = import ../crate/compile-env.nix {inherit lib;};

  generator = import ../generator.nix {inherit lib cargo-nix;};
  vendor = import ../vendor {inherit lib;};

  # Runs the generator's `--check` against a checked-in file. It compares
  # parsed forms with nix-instantiate, so formatting does not count.
  isCurrent = name: src: checked: message:
    generator.run {
      inherit (settings.toolchain.host.host) pkgs;
      inherit name src;
      attrs.nativeBuildInputs = [settings.toolchain.host.host.pkgs.nix];
      script = command: ''
        export NIX_STATE_DIR=$TMPDIR/state HOME=$TMPDIR
        cp ${checked} Cargo.nix
        if ! ${command} --output Cargo.nix --check; then
          echo ${lib.escapeShellArg message} >&2
          exit 1
        fi

        touch $out
      '';
    };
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
      isCurrent "cargo-nix-is-current" src cargoNix "Cargo.nix is out of date. Regenerate it with: nix run github:troymoder/cargo-nix#generate";

  /**
  `cargo deny check`: a flake check that runs
  [cargo-deny](https://github.com/EmbarkStudios/cargo-deny) on the
  workspace's `src` and its `Cargo.lock`. Its configuration is the
  `deny.toml` that cargo-deny finds in `src`, or `config`. Advisories come
  from the copy of [RustSec's advisory-db](https://github.com/rustsec/advisory-db)
  pinned with cargo-nix, and are as recent as that pin. Only the default
  `db-urls` is available.

  # Inputs

  `checks`
  : The checks to run, from `advisories`, `bans`, `licenses` and `sources`.
    Default: all of them.

  `config`
  : A cargo-deny configuration file. A path, or a string naming a file, such
    as `"${src}/deny.toml"` in a fetched source.

  # Example

  ```nix
  checks.${system} = {
    deny = cargo.deny { };
    licenses = cargo.deny { checks = [ "licenses" ]; config = ./licenses.toml; };
  };
  ```
  */
  deny = args: let
    allowed = ["checks" "config"];
    unknown = lib.subtractLists allowed (lib.attrNames args);
    inherit (generation) src;
    inherit (settings.toolchain.host.host) pkgs;
    vendored = vendor {
      inherit pkgs;
      lockFile = src + "/Cargo.lock";
    };
  in
    assert lib.assertMsg (unknown == []) "cargo-nix: `deny` takes no argument `${lib.head (unknown ++ [""])}`. It takes ${lib.concatStringsSep ", " allowed}.";
      pkgs.runCommand "cargo-deny" {
        nativeBuildInputs = [
          pkgs.cargo
          pkgs.cargo-deny
        ];
      } ''
        mkdir .cargo
        cp ${vendored.directory}/.cargo/config.toml .cargo/config.toml
        export CARGO_HOME=$PWD/.cargo

        # cargo-deny looks for the default database under this name, a hash of
        # its url, and takes its age from the time of .git/FETCH_HEAD.
        db=.cargo/advisory-dbs/advisory-db-3157b0e258782691
        mkdir -p $db/.git
        ln -s ${cargo-nix.advisoryDb}/* $db/
        touch $db/.git/FETCH_HEAD

        cargo-deny --color never --offline --locked --manifest-path ${src}/Cargo.toml \
          ${lib.optionalString (args ? config) "--config ${args.config}"} \
          check ${lib.escapeShellArgs (args.checks or [])}
        touch $out
      '';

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
        exec ${(cargo-nix.toolsFor host.pkgs).cargo-nix}/bin/cargo-nix \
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
      isCurrent "std-cargo-nix-is-current" rustSrc stdCargoNix "The checked-in std Cargo.nix is out of date. Regenerate it with the workspace's generateStd.";

  /**
  What it takes to compile a crate of your own against a package, as one of
  its tests: the package's lib, dependencies and dev-dependencies, its
  features, profile, `rustflags` and build script output. It is what the
  package's doctests are compiled with, for a tool that compiles code while
  its tests run, such as a UI test runner.

  It takes `package` or `src` to name one package, and `features`,
  `noDefaultFeatures`, `allFeatures` and `profile`, as `test` does.

  The result has:

  `rustc`
  : The toolchain's compiler, for `nativeBuildInputs`.

  `driver`
  : The program `setup` expects to run: `rustc`.

  `flagSets`
  : The command line in named sets, each a list: `platform`, `profile`,
    `rustflags`, `paths`, `crate` and `dependencies`. The crate being
    compiled adds its name, source, lints and output. `dependencies` holds the `--extern` and search
    flags that reach the package and what it depends on.

  `args`
  : The sets joined in that order. A build script's output is only known
    once it runs, so a build uses `setup` instead.

  `envSets`
  : The variables cargo would set, in named sets: `package`, `target`,
    `toolchain`, `buildScript` and `driver`.

  `env`
  : The sets merged, for a derivation's `env`.

  `setup`
  : Shell code that sets the array `rustcArgs` to `args` with what the build
    scripts printed. The crate's name, source, crate type and output are
    left to the caller.

  # Example

  ```nix
  environment = cargo.compileEnv { package = "macros"; };

  checks.${system}.expands = pkgs.runCommand "expands" {
    nativeBuildInputs = [ environment.rustc ];
    inherit (environment) env;
  } ''
    ${environment.setup}
    rustc "''${rustcArgs[@]}" --crate-name expands --crate-type lib \
      --emit metadata -o $TMPDIR/out ${./tests/expands.rs}
    touch $out
  '';
  ```
  */
  compileEnv = args: let
    allowed = ["package" "src" "features" "noDefaultFeatures" "allFeatures" "profile"];
    unknown = lib.subtractLists allowed (lib.attrNames args);
    inherit (resolved args "test") crates;
    crate = lib.head crates;
    library = libTarget crate.package;
  in
    assert lib.assertMsg (unknown == []) "cargo-nix: `compileEnv` takes no argument `${lib.head (unknown ++ [""])}`. It takes ${lib.concatStringsSep ", " allowed}.";
    assert lib.assertMsg (lib.length crates == 1) "cargo-nix: `compileEnv` needs one package, named with `package` or `src`.";
    assert lib.assertMsg (library != null) "cargo-nix: `compileEnv` compiles against `${crate.package.name}`'s lib, and it has none.";
      compileEnv.describe (crate.call {
        target = library;
        doctest = (cargo-nix.toolsFor settings.toolchain.host.host.pkgs).cargo-nix-doctest;
      });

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
