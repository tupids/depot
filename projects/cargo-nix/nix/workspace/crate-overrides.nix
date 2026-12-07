# Applies the workspace's `crates` module: each package's manifest entry
# before features are resolved, and each crate after.
{lib}: let
  inherit (lib) mkBefore mkDefault optional;
  crateModule = import ../options/crate.nix {inherit lib;};

  # The manifest phase reads `manifest` alone. The crate's other settings
  # are kept unchecked, since its targets are only known once it is done.
  manifestModule = package: {
    freeformType = lib.types.lazyAttrsOf lib.types.raw;
    options.manifest = (crateModule package).options.manifest;
  };
  changes = import ./changes.nix {inherit lib;};

  # The crates module's definitions by key, each a module, evaluated with a
  # scope's arguments.
  definitionsOf = cratesModule: specialArgs:
    removeAttrs
    (lib.evalModules {
      inherit specialArgs;
      modules = [
        {freeformType = lib.types.attrsOf lib.types.deferredModule;}
        cratesModule
      ];
    })
    .config ["_module"];

  # A key naming no package is refused, so a misspelled one never does
  # nothing in silence.
  checked = packages: definitions: let
    known = lib.attrNames packages ++ lib.mapAttrsToList (_: package: package.name) packages;
    unknown = lib.subtractLists known (lib.attrNames definitions);
  in
    assert lib.assertMsg (unknown == [])
    "cargo-nix: crates has `${lib.head unknown}`, which is no package in Cargo.nix. Key a crate by its name, or by `name-version` for one version."; definitions;

  # A crate's modules: those for its name, then those for its version.
  modulesFor = definitions: key: name:
    optional (definitions ? ${name}) definitions.${name}
    ++ optional (key != name && definitions ? ${key}) definitions.${key};

  unavailable = name: what:
    throw "cargo-nix: `manifest` is applied before ${what}, so a crates module that sets it cannot use `${name}`.";

  # The entry as definitions. Lists come first, so changes append after
  # them, and single values can be replaced without mkForce. The module
  # system orders other modules' list items newest first.
  manifestBase = package:
    lib.mapAttrs (field: value:
      if lib.isList value
      then mkBefore value
      else if field == "features"
      then lib.mapAttrs (_: mkBefore) value
      else if lib.elem field ["name" "version" "source"]
      then value
      else mkDefault value)
    package;

  # Where a target's settings are in the crate's config, or null for a kind
  # with no options.
  settingsAt = config: target:
    if target.kind == "lib"
    then config.lib
    else if target.kind == "custom-build"
    then config.buildScript
    else if lib.elem target.kind ["bin" "test" "bench" "example"]
    then config.${target.kind}.${target.name}
    else null;

  # What a crate is compiled with, as definitions in the same way. Each target
  # starts from `default`, and from its region of `src`, so a new `src`
  # reaches every target.
  crateBase = crate: {config, ...}: let
    inherit (crate) settings;
    regions = crate.regionsOf config.src;
    region = target: lib.mkIf (regions != null) regions."${target.kind}/${target.name}";
    fromDefault = target:
      {
        src = region target;
        rustflags = mkBefore config.default.rustflags;
        profile = lib.mapAttrs (_: mkDefault) config.default.profile;
        deps = mkBefore config.default.deps;
        devDeps = mkBefore config.default.devDeps;
        env = lib.mapAttrs (_: mkDefault) config.default.env;
        nativeBuildInputs = mkBefore config.default.nativeBuildInputs;
        buildInputs = mkBefore config.default.buildInputs;
        overrideAttrs = mkBefore config.default.overrideAttrs;
      }
      // lib.optionalAttrs (lib.elem target.kind ["lib" "bin" "example"]) {
        rustdocflags = mkBefore config.default.rustdocflags;
      };
    atTarget = target: definition:
      if target.kind == "lib"
      then {lib = definition;}
      else if lib.elem target.kind ["bin" "test" "bench" "example"]
      then {${target.kind}.${target.name} = definition;}
      else {};
    script = lib.findFirst (target: target.kind == "custom-build") null crate.package.targets;
  in
    {
      imports = map (target: atTarget target (fromDefault target)) crate.package.targets;
      src = mkDefault settings.src;
      default = {
        rustflags = mkBefore settings.rustflags;
        rustdocflags = mkBefore settings.rustdocflags;
        deps = mkBefore settings.deps;
        devDeps = mkBefore settings.devDeps;
        profile = lib.mapAttrs (_: mkDefault) settings.profile;
      };
    }
    // lib.optionalAttrs (script != null) {
      buildScript = {
        src = region script;
        profile = lib.mapAttrs (_: mkDefault) settings.buildScriptProfile;
        deps = mkBefore settings.buildDeps;
      };
    };

  # A crates.io or git package given files of its own, such as another
  # project's copy of the crate, is still resolved with the dependencies and
  # features of the release Cargo.lock names. So the files have to be that
  # release. Only a `src` set above `mkDefault` is read, since the default is
  # a fetch, which evaluation must not build.
  sameRelease = crate: evaluated: let
    inherit (crate) package;
    inherit (evaluated.config) src;
    manifest = "${src}/Cargo.toml";
    version = (lib.importTOML manifest).package.version or null;
  in
    package.source.type
    == "path"
    || evaluated.options.src.highestPrio >= (mkDefault null).priority
    || !(builtins.isPath src || lib.isStringLike src)
    || !builtins.pathExists manifest
    || !builtins.isString version
    || lib.assertMsg (version == package.version)
    "cargo-nix: crates.${package.name}.src is version ${version} of ${package.name}, and Cargo.lock has ${package.version}. Cargo.nix lists the dependencies and features of ${package.version}, so publish ${version} and update Cargo.lock, or give the files of ${package.version}.";

  apply = crate: config: let
    splits = crate.regionsOf config.src != null;
    targetSettings = target: let
      at = settingsAt config target;
    in
      if target.kind == "custom-build"
      then lib.optionalAttrs splits {inherit (at) src;}
      else
        {
          inherit (at) rustflags profile deps devDeps;
          rustdocflags = at.rustdocflags or [];
          changes = changes.of at;
          testChanges = lib.optionals (at ? test) (changes.of at.test);
          doctestChanges = lib.optionals (at ? doctest) (changes.of at.doctest);
        }
        // lib.optionalAttrs splits {inherit (at) src;};
    hasScript = config ? buildScript;
  in
    crate.override (old:
      {
        inherit (config) src;
        inherit (config.default) rustflags rustdocflags profile deps devDeps;
        targets =
          lib.listToAttrs (map (target: lib.nameValuePair "${target.kind}/${target.name}" (targetSettings target))
            (lib.filter (target: settingsAt config target != null) crate.package.targets));
      }
      // lib.optionalAttrs hasScript {
        buildScriptProfile = config.buildScript.profile;
        buildDeps = config.buildScript.deps;
        scriptOverrides = (old.scriptOverrides or []) ++ changes.of config.buildScript;
        buildScriptOverrides = (old.buildScriptOverrides or []) ++ changes.of config.buildScript.run;
      });
in {
  # The packages of `data` with their manifest changes, for one platform.
  # Crates do not exist yet, so only the platform's arguments are given.
  manifests = {
    data,
    cratesModule,
    platform,
  }: let
    arguments = {
      pkgs = platform.targetPkgs;
      toolchain = platform;
      inherit (platform) triple;
      target = platform.name;
      category = unavailable "category" "crates are built for a category";
      crates = unavailable "crates" "crates exist";
    };
    definitions = checked data.packages (definitionsOf cratesModule arguments);
    change = key: package: let
      modules = modulesFor definitions key package.name;
    in
      if modules == []
      then package
      else
        lib.filterAttrs (_: value: value != null) (
          removeAttrs
          (lib.evalModules {
            specialArgs =
              arguments
              // {
                inherit package;
                name = key;
                base = unavailable "base" "crates exist";
              };
            modules = [(manifestModule package) {manifest = manifestBase package;}] ++ modules;
          })
          .config
          .manifest ["_module"]
        );
  in
    if definitions == {}
    then data
    else data // {packages = lib.mapAttrs change data.packages;};

  # An overlay over one scope's crate set that applies the crates module.
  overlay = {
    packages,
    cratesModule,
  }: final: previous: let
    arguments = {
      inherit (previous) pkgs toolchain triple target category;
      crates = final;
    };
    definitions = checked packages (definitionsOf cratesModule arguments);
    change = key: crate: let
      modules = modulesFor definitions key packages.${key}.name;
      evaluated = lib.evalModules {
        specialArgs =
          arguments
          // {
            name = key;
            base = crate;
          };
        modules = [(crateModule crate.package) (crateBase crate)] ++ modules;
      };
    in
      if modules == []
      then crate
      else assert sameRelease crate evaluated; apply crate evaluated.config;
  in
    if definitions == {}
    then {}
    else lib.mapAttrs change (builtins.intersectAttrs packages previous);
}
