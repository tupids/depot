# One platform of a toolchain: the value crates and commands compile with. The
# toolchain makes one for its host and one for each named target.
{lib}: let
  table = import ./targets.nix;
  inherit (import ./cfg-flags.nix {inherit lib;}) withFlags namesCpu;
  platformOfTriple = import ./platform.nix {inherit lib;};

  forPlatform = {
    # The toolchain target this platform is.
    name,
    # The toolchain's host platform, which compiles this platform's build
    # scripts and proc-macros with the host's own settings. Null for the host
    # itself. A target with the host's triple and settings then makes the
    # same derivations as the host.
    hostPlatform ? null,
    # The build machine's package set.
    buildPkgs,
    # The package set for this platform: its C compiler, linker and libraries.
    # Null for a platform that links without them, such as wasm.
    pkgs,
    triple,
    # The Rust release from `rustToolchain`, which gives each derivation a
    # toolchain cut to what it uses. Null with `rustc`.
    release ? null,
    # False when the platform's std comes from elsewhere, so the release's
    # is left out.
    prebuiltStd ? true,
    rustc,
    clippy,
    llvmTools,
    linker,
    runner,
    rustflags,
    rustdocflags,
    env,
    cargoConfig,
    cargoConfigIgnore,
    # What rustc prints for `--print cfg --target <triple>`, without
    # rustflags.
    cfg,
  }: let
    config = import ./cargo-config.nix {inherit lib;} {inherit cargoConfig cargoConfigIgnore triple;};

    # Derivations run on the build machine whatever they compile for. Without
    # a package set for this platform, they get no C compiler at all, so a
    # build script cannot reach the build machine's one by mistake.
    derivationPkgs =
      if pkgs != null
      then pkgs
      else buildPkgs // {stdenv = buildPkgs.stdenvNoCC;};

    # True when `pkgs` is this platform's own package set.
    native = pkgs != null && triple == pkgs.stdenv.hostPlatform.rust.rustcTarget;

    baseCfg = cfg // {inherit triple;};
    # The std a slice of the release carries.
    targets = lib.optional prebuiltStd triple;
    platform =
      if native
      then pkgs.stdenv.hostPlatform
      else platformOfTriple triple;
    cc = pkgs.stdenv.cc;
    defaultPkgs = derivationPkgs;

    self = {
      pkgs = derivationPkgs;
      # The package set the crates module is given, null without one.
      targetPkgs = pkgs;
      inherit
        name
        triple
        runner
        ;
      # The cfg set without rustflags, for std's own toolchain.
      printedCfg = cfg;
      # Which configuration tables apply depends on the triple's own cfg.
      rustflags = config.rustflags baseCfg ++ rustflags;
      rustdocflags = config.rustdocflags ++ rustdocflags;
      env = config.env // env;

      inherit release;

      # The directory holding llvm-profdata and llvm-cov. nixpkgs' rustc
      # names its LLVM, and a toolchain bundle carries them when it has the
      # `llvm-tools` component.
      llvmTools =
        if llvmTools != null
        then "${llvmTools}/bin"
        else if release != null
        then release.llvmTools
        else if rustc == null || rustc ? llvmPackages
        then "${self.rustc.llvmPackages.llvm}/bin"
        else "${rustc}/lib/rustlib/${defaultPkgs.stdenv.buildPlatform.rust.rustcTarget}/bin";

      rustc =
        if release != null
        then release.slice {inherit targets;}
        else if rustc != null
        then rustc
        else defaultPkgs.buildPackages.rustc;

      # Toolchain bundles ship clippy-driver next to rustc. nixpkgs' rustc
      # does not, even when it is given explicitly.
      clippy =
        if release != null
        then
          release.slice {
            inherit targets;
            tools = ["clippy"];
          }
        else if clippy != null
        then clippy
        else if rustc != null && !(rustc ? llvmPackages)
        then rustc
        else defaultPkgs.buildPackages.clippy;

      # The package with `bin/rustdoc`, which only documentation and
      # doctests take.
      rustdoc =
        if release != null
        then
          release.slice {
            inherit targets;
            tools = ["rustdoc"];
          }
        else self.rustc;

      # A foreign triple has no matching C compiler here, so rustc's own
      # linker is used.
      linker =
        if linker != null
        then linker
        else if native
        then "${cc}/bin/${cc.targetPrefix}cc"
        # nixpkgs' rustc ships no wasm linker, unlike the official toolchains.
        else if rustc == null && release == null && lib.hasPrefix "wasm" triple
        then "${buildPkgs.lld}/bin/wasm-ld"
        else null;

      # What platform-specific dependencies are matched against: the
      # triple's own values with what the rustflags change in them.
      cfg = withFlags baseCfg self.rustflags;

      # Cargo names a wasm executable `name.wasm`. nixpkgs' platform data has
      # no suffix for it.
      executableSuffix =
        if lib.hasPrefix "wasm" triple
        then ".wasm"
        else platform.extensions.executable;
      canRun = native && pkgs.stdenv.buildPlatform.canExecute pkgs.stdenv.hostPlatform;

      # The variable cargo reads `runner` from. nextest and the doctest
      # harness read it too.
      runnerVariable = "CARGO_TARGET_${lib.toUpper (lib.replaceStrings ["-"] ["_"] triple)}_RUNNER";

      # Build scripts and proc-macros are compiled by this side's rustc, for
      # the build machine. A proc-macro is loaded by the rustc that compiles
      # its user, which accepts it only from the same release. With the
      # default rustc, a cross target's is its package set's
      # buildPackages.rustc, a different derivation from the host's built
      # from the same nixpkgs, so the release matches. A package set that is
      # itself cross compiled gets a plain side for its build machine.
      host =
        if hostPlatform != null
        then hostPlatform
        else if native && pkgs.stdenv.buildPlatform == pkgs.stdenv.hostPlatform
        then self
        else
          forPlatform {
            inherit name;
            buildPkgs = defaultPkgs.buildPackages;
            pkgs = defaultPkgs.buildPackages;
            triple = defaultPkgs.buildPackages.stdenv.hostPlatform.rust.rustcTarget;
            inherit release;
            rustc =
              if release != null
              then null
              else self.rustc;
            clippy =
              if release != null
              then null
              else self.clippy;
            inherit (self) env;
            cfg = table.${defaultPkgs.buildPackages.stdenv.hostPlatform.rust.rustcTarget};
            # The build machine's side reads no cargo configuration.
            cargoConfig = null;
            cargoConfigIgnore = [];
            llvmTools = null;
            linker = null;
            runner = null;
            rustflags = [];
            rustdocflags = [];
          };
    };
  in
    config.checkIgnores (
      lib.warnIf (cfg == (table.${triple} or null) && namesCpu self.rustflags)
      "cargo-nix: the rustflags name a `target-cpu`, whose features cargo would match dependencies against and cargo-nix does not know. If a dependency depends on one, set the platform's `cfg` with those features, which also silences this."
      self
    );
in
  forPlatform
