# Cargo profiles: the settings that apply to a crate, and the rustc flags they
# become. Cargo.nix carries the manifest's `[profile]` tables as `profiles`.
{lib}: let
  inherit (lib) optionals;

  # Cargo's own defaults for its two root profiles.
  builtin = {
    dev = {
      opt-level = 0;
      debug = true;
      debug-assertions = true;
      overflow-checks = true;
      codegen-units = 256;
    };
    release = {
      opt-level = 3;
      debug = false;
      debug-assertions = false;
      overflow-checks = false;
      codegen-units = 16;
    };
  };

  # Cargo's default for build scripts, proc-macros and their dependencies. They
  # only run during the build, so compiling them fast matters more.
  defaultBuildOverride = {
    opt-level = 0;
    codegen-units = 256;
    debug = false;
  };

  # Cargo's `test` and `bench` profiles inherit these without saying so.
  implicitParents = {
    test = "dev";
    bench = "release";
  };

  # A profile over the one it inherits. As in cargo, its `build-override`
  # and each of its `package` tables add to the inherited ones field by field.
  layer = parent: child: let
    packages = (parent.package or {}) // child.package or {};
  in
    parent
    // child
    // lib.optionalAttrs (parent ? package || child ? package) {
      package = lib.mapAttrs (key: _: (parent.package.${key} or {}) // child.package.${key} or {}) packages;
    }
    // lib.optionalAttrs (parent ? build-override || child ? build-override) {
      build-override = (parent.build-override or {}) // child.build-override or {};
    };

  named = profiles: name: let
    declared = profiles.${name} or {};
    parent = declared.inherits or implicitParents.${name} or null;
  in
    if builtin ? ${name}
    then layer builtin.${name} declared // {root = name;}
    else if parent == null
    then
      throw "cargo-nix: no profile `${name}`. The workspace manifest defines: ${
        lib.concatStringsSep ", " (lib.attrNames (builtin // implicitParents // profiles))
      }"
    else layer (named profiles parent) declared;

  hasDebug = settings:
    !lib.elem (settings.debug or false) [
      false
      0
      "none"
    ];
in {
  # One crate's settings, in cargo's precedence: its own `package` table, then
  # `package."*"` for crates outside the workspace, then `build-override`.
  settingsFor = {
    profiles,
    name,
    package,
    isMember,
    isHost,
  }: let
    base = named profiles name;
    packages = base.package or {};
  in
    removeAttrs
    (
      base
      // lib.optionalAttrs isHost (defaultBuildOverride // (base.build-override or {}))
      // lib.optionalAttrs (!isMember) (packages."*" or {})
      // (packages.${package.name} or {})
      // (packages."${package.name}@${package.version}" or {})
    )
    [
      "package"
      "build-override"
      "inherits"
    ];

  # What a build script is told in `PROFILE`: the root profile's name, which
  # cargo calls `debug` for `dev`.
  buildScriptProfile = settings:
    if settings.root == "release"
    then "release"
    else "debug";

  inherit hasDebug;

  flagsFor = {
    settings,
    # True when the unit is linked into something that runs.
    linked,
    # False where rustc refuses LTO: a crate type among the outputs that is
    # not linked, such as `rlib` next to `cdylib`. Cargo's `can_lto` in
    # core/compiler/lto.rs leaves those to the LTO of the final artifact.
    canLto,
    # False where cargo ignores `panic`: tests, and the host side.
    canAbort,
  }: let
    toggle = value:
      if value
      then "on"
      else "off";
    debug = settings.debug or false;
    lto = settings.lto or false;
    strip = settings.strip or "none";
    stripValue =
      if strip == true
      then "symbols"
      else if strip == false
      then "none"
      else strip;
  in
    [
      "-C"
      "opt-level=${toString settings.opt-level}"
      "-C"
      "codegen-units=${toString settings.codegen-units}"
      "-C"
      "debug-assertions=${toggle settings.debug-assertions}"
      "-C"
      "overflow-checks=${toggle settings.overflow-checks}"
    ]
    ++ optionals (hasDebug settings) [
      "-C"
      "debuginfo=${
        if debug == true
        then "2"
        else toString debug
      }"
    ]
    ++ optionals (canAbort && (settings.panic or "unwind") == "abort") [
      "-C"
      "panic=abort"
    ]
    ++ optionals (settings ? split-debuginfo) [
      "-C"
      "split-debuginfo=${settings.split-debuginfo}"
    ]
    ++ optionals (linked && (settings.rpath or false)) [
      "-C"
      "rpath"
    ]
    ++ optionals (linked && canLto && lto != false) [
      "-C"
      "lto=${
        if lto == true
        then "fat"
        else lto
      }"
    ]
    # Cargo strips the standard library's debug info when the profile has none.
    ++ optionals linked [
      "-C"
      "strip=${
        if stripValue == "none" && !hasDebug settings
        then "debuginfo"
        else stripValue
      }"
    ]
    ++ (settings.rustflags or []);
}
