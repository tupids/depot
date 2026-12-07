# The toolchain's options: the compiler, the host and the named targets.
{
  lib,
  cargo-nix,
}: {config, ...}: let
  inherit (lib) mkOption types literalExpression;
  table = cargo-nix.targets;
  hostTriple = config.pkgs.stdenv.hostPlatform.rust.rustcTarget;

  # Text that is a string, or a path or package written as its store path.
  text = types.coercedTo (types.either types.path types.package) toString types.str;

  # A cfg set is replaced whole. A partial merge would make a set rustc does
  # not print, and dependencies would be picked for another platform.
  cfgType =
    types.uniq (types.addCheck types.attrs (value: value ? names && value ? values))
    // {
      description = "a cfg set { names; values; } as rustc --print cfg prints it";
    };

  buildStd = types.submodule {
    options = {
      crates = mkOption {
        type = types.listOf types.str;
        default = [
          "std"
          "panic_abort"
        ];
        description = "The standard library crates to build, as cargo's `-Zbuild-std` lists them.";
      };
      features = mkOption {
        type = types.listOf types.str;
        default = [];
        description = "Features for them, as cargo's `-Zbuild-std-features`.";
      };
    };
  };

  # What the host and every target can set. Nothing passes between them.
  platformOptions = {
    linker = mkOption {
      type = types.nullOr text;
      default = null;
      defaultText = literalExpression "the platform's C compiler, wasm-ld for wasm with nixpkgs' rustc, or rustc's own";
      description = "The linker, passed as `-C linker`.";
    };
    runner = mkOption {
      type = types.nullOr text;
      default = null;
      description = ''
        Runs the platform's executables, as cargo's `target.<triple>.runner`. A
        target needs one to be tested when the host cannot run it.
      '';
    };
    rustflags = mkOption {
      type = types.listOf types.str;
      default = [];
      description = ''
        Extra rustc flags. `--cfg` and `-C target-feature` also change the cfg
        values dependencies are matched against, as for cargo.
      '';
    };
    rustdocflags = mkOption {
      type = types.listOf types.str;
      default = [];
      description = "Extra rustdoc arguments.";
    };
    env = mkOption {
      type = types.attrsOf text;
      default = {};
      description = "Variables for rustc, build scripts and test runs, like cargo's `[env]`.";
    };
    buildStd = mkOption {
      type = types.coercedTo types.bool (wanted:
        if wanted
        then {}
        else null) (types.nullOr buildStd);
      default = null;
      example = literalExpression ''{ crates = [ "core" "alloc" ]; }'';
      description = ''
        Build the standard library from rust-src, as cargo's `-Zbuild-std`.
        `true` builds std and panic_abort. Needs the toolchain's `stdCargoNix`.
      '';
    };
  };

  cfgOption = mkOption {
    type = cfgType;
    defaultText = literalExpression "cargo-nix.lib.targets.<triple>";
    description = ''
      What `rustc --print cfg --target <triple>` prints for this rustc, without
      rustflags. cargo-nix only uses it to choose `[target.'cfg(…)']`
      dependencies and configuration tables, and for build scripts'
      `CARGO_CFG_*`, so it has to agree with rustc. Set it for a triple
      nixpkgs' rustc does not know, as a whole value, or with
      `cargo-nix.lib.rustcCfg`, which asks the compiler.
    '';
  };

  tableEntry = triple:
    table.${
      triple
    } or (throw "cargo-nix: there are no cfg values for `${triple}`, which nixpkgs' rustc does not know. Set the target's `cfg`, as a whole value such as lib.recursiveUpdate cargo-nix.lib.targets.<a close triple> { values = { … }; }, or from the compiler with cargo-nix.lib.rustcCfg { inherit pkgs rustc; triple = \"${triple}\"; }.");

  host = {config, ...}: {
    options =
      platformOptions
      // {
        cfg = cfgOption;
        triple = mkOption {
          type = types.str;
          readOnly = true;
          description = "The host's triple, from `pkgs`. Read it, as `config.host.triple`, to decide a target.";
        };
        pkgs = mkOption {
          type = types.raw;
          readOnly = true;
          description = "The host's package set, which is the toolchain's `pkgs`.";
        };
      };
    config.cfg = lib.mkDefault (tableEntry config.triple);
  };

  target = {config, ...}: {
    options =
      platformOptions
      // {
        cfg = cfgOption;
        triple = mkOption {
          type = types.str;
          example = "aarch64-unknown-linux-gnu";
          description = "The rustc target triple.";
        };
        pkgs = mkOption {
          type = types.nullOr types.raw;
          defaultText = literalExpression "the host's pkgs for the host's triple, else null";
          description = ''
            The package set for the target, such as a `pkgsCross.*`, for its C
            linker, C compiler and libraries. Without one the target gets no C
            toolchain, which suits wasm, and the crates module sees `pkgs = null`.
          '';
        };
      };
    config = {
      cfg = lib.mkDefault (tableEntry config.triple);
      pkgs = lib.mkDefault (
        if config.triple == hostTriple
        then hostPkgs
        else null
      );
    };
  };
  hostPkgs = config.pkgs;
in {
  options = {
    pkgs = mkOption {
      type = types.raw;
      description = "The host's package set.";
    };
    rustToolchain = mkOption {
      type = types.nullOr (types.either types.path (types.attrsOf types.raw));
      default = null;
      example = literalExpression "./rust-toolchain.toml";
      description = ''
        A rust-toolchain.toml, or its `[toolchain]` table as a set, to build with
        that official Rust release instead of `rustc`. Each derivation gets a
        toolchain with only what it uses: rustc and std for the platform it
        compiles for, with rustdoc to document, clippy to lint, and llvm-tools
        for a coverage report. The file's `components`, with those of its
        `profile`, and its `targets` are all a build may use, and one that needs
        another fails evaluation.
      '';
    };
    rustc = mkOption {
      type = types.nullOr types.package;
      default = null;
      defaultText = literalExpression "nixpkgs' rustc";
      description = "The compiler. It must ship std for the host and for every target that does not set `buildStd`. Not with `rustToolchain`.";
    };
    clippy = mkOption {
      type = types.nullOr types.package;
      default = null;
      defaultText = literalExpression "the one in rustc when that is a bundle, else nixpkgs' clippy";
      description = "`clippy-driver` of the same release.";
    };
    llvmTools = mkOption {
      type = types.nullOr types.package;
      default = null;
      defaultText = literalExpression "nixpkgs' rustc's LLVM, or a bundle's llvm-tools component";
      description = "A package with `bin/llvm-profdata` and `bin/llvm-cov` from rustc's LLVM, for coverage.";
    };
    host = mkOption {
      type = types.submodule host;
      default = {};
      description = ''
        The host's settings. They also apply to every target's build scripts and
        proc-macros, which run on the host. A target's own crates get only the
        target's settings.
      '';
    };
    targets = mkOption {
      type = types.attrsOf (types.submodule target);
      default = {};
      apply = targets:
        assert lib.assertMsg (!(targets ? host))
        "cargo-nix: a toolchain target cannot be called `host`. The host's settings go in the toolchain's `host`."; targets;
      description = ''
        The platforms to build for besides the host, by a name you choose. Each is
        `cargo.toolchain.<name>` on the workspace.
      '';
    };
    cargoConfig = mkOption {
      type = types.nullOr types.path;
      default = null;
      description = ''
        A `.cargo/config.toml`. Its rustflags from each target's matching
        `[target.<triple>]` and `[target.'cfg(…)']` tables, or from `[build]` when
        those have none, its `[build] rustdocflags` and its `[env]` apply. Any other
        setting is refused until `cargoConfigIgnore` covers it.
      '';
    };
    cargoConfigIgnore = mkOption {
      type = types.listOf types.str;
      default = [];
      example = [
        "alias"
        "target.*.linker"
      ];
      description = ''
        TOML key paths of settings in `cargoConfig` to leave out. A path covers
        everything below it, and `*` stands for any one key. An ignored setting is
        left out even when it would apply. `\.` and `\*` are a literal dot and
        star in a key, and `\\` a backslash. A path matching no setting is
        refused.
      '';
    };
    stdCargoNix = mkOption {
      type = types.nullOr types.raw;
      default = null;
      description = ''
        The Cargo.nix of the standard library in rust-src, written by the
        workspace's `generateStd`. Needed once any platform builds std.
        `cargo-nix.lib.generateCargoNix` generates it during evaluation instead.
      '';
    };
    rustSrc = mkOption {
      type = types.nullOr types.raw;
      default = null;
      defaultText = literalExpression "nixpkgs' rust-src, or the one inside a bundle";
      description = "rust-src's `library` directory.";
    };
  };

  config.host = {
    triple = hostTriple;
    pkgs = hostPkgs;
  };
}
