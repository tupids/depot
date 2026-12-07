# What every compiler call for one cargo target shares, whichever driver runs it: the platform,
# profile, rustflags, the crate's features and remapped paths, its dependencies and the variables
# cargo sets. The drivers in nix/crate/drivers/ add what their program needs and how it runs, and
# nix/crate/rustc-unit.nix makes a derivation of the result.
{lib}: let
  inherit (lib) concatMap optionals optionalAttrs;
  profiles = import ./profile.nix {inherit lib;};
  packageEnv = import ./package-env.nix {inherit lib;};
  closure = import ./closure.nix {inherit lib;};
  inherit
    (import ./names.nix {inherit lib;})
    crateName
    targetTmpdir
    ;

  # Applies what a build script printed to the rustc command line. Search
  # paths from every dependency are needed to link. The rest is for the
  # package's own targets only, as in cargo.
  readBuildOutput = builtins.readFile ./read-build-output.sh;
in rec {
  # The order the flag sets join in. Later flags win, so the profile comes
  # before `rustflags`, and the crate's `[lints]` after both, as under cargo.
  # A driver adds `target`, `lints` and `output`.
  flagOrder = ["target" "platform" "profile" "rustflags" "paths" "crate" "dependencies" "lints" "output"];
  joinFlags = flags: concatMap (set: flags.${set} or []) flagOrder;

  # The order the variable sets merge in, from the widest to the narrowest.
  # A driver adds `driver`.
  envOrder = ["package" "target" "toolchain" "buildScript" "driver"];
  joinEnv = env: lib.foldl' (all: set: all // env.${set} or {}) {} envOrder;

  # Adds the build scripts' output and std's remapped paths to `rustcArgs`.
  # It reads the shell variables named like a call's `attrs`.
  applyBuildOutputs = ''
    ${readBuildOutput}
    for file in "''${dependencyBuildOutputs[@]}"; do
      readBuildOutput "$file" 0
    done

    if [[ -n $buildOutput ]]; then
      readBuildOutput "$buildOutput" 1
    fi

    # With rust-src in the sysroot, rustc writes std's paths there into the
    # output, which would hold on to the whole toolchain. Official builds
    # name them /rustc/<commit>.
    if [[ -n $remapRustSrc ]]; then
      sysroot=$("$driver" --print sysroot)
      if [[ -d $sysroot/lib/rustlib/src/rust ]]; then
        commit=$("$sysroot/bin/rustc" -vV | sed -n 's/^commit-hash: //p')
        rustcArgs+=(--remap-path-prefix "$sysroot/lib/rustlib/src/rust=/rustc/$commit")
      fi
    fi
  '';

  # Runs the call's driver with its arguments, for a driver's `command`.
  run = ''env "''${binaryVariables[@]}" "$driver" "''${rustcArgs[@]}"'';

  # The environment of one cargo target.
  make = {
    toolchain,
    package,
    src,
    target,
    # "lib", "bin", "test", "bench", "example" or "custom-build".
    kind,
    # True compiles the target as a test harness.
    test ? false,
    features,
    externs,
    # The crates rustc locates for `externs`, given when the caller has them.
    transitive ? closure externs,
    metadata,
    isMember,
    # The derivation that ran the package's build script, if it has one.
    buildScript ? null,
    lints ? [],
    # The profile settings that apply to this crate.
    profile,
    canAbort ? false,
    # Extra flags for this crate alone.
    rustflags ? [],
    # False leaves the source's real store path in the output.
    remapPath ? true,
    # True when the workspace builds libraries in two steps.
    pipelining ? false,
  }: let
    # An example can be a library too, with crate types of its own.
    crateTypes =
      if (kind == "lib" || kind == "example") && !test
      then target.crate_types
      else ["bin"];
    found = lib.attrValues transitive;

    name =
      if kind == "custom-build"
      then "build_script_build"
      else crateName target.name;

    # How the output is linked, which decides what a build script's link
    # instructions apply to.
    linkKind =
      if kind == "bench"
      then "bench"
      else if test
      then "test"
      else if kind != "lib"
      then kind
      else if lib.elem "cdylib" crateTypes
      then "cdylib"
      else "rlib";
  in rec {
    inherit toolchain package src target kind test metadata pipelining lints crateTypes name linkKind found;
    inherit (target) edition;
    targetName = target.name;

    # A library that is not linked here only reads what its dependencies
    # declare. Anything linked needs their code, including a dylib or
    # staticlib, which rustc writes beside an rlib.
    compilesLibrary = kind == "lib" && !test && lib.all (type: lib.elem type ["lib" "rlib"]) crateTypes;

    # The `proc_macro` crate is not in the prelude. Cargo names it for a
    # proc-macro target however it is compiled, including as its own tests.
    namesProcMacro = optionals (lib.elem "proc-macro" target.crate_types) [
      "--extern"
      "proc_macro"
    ];

    # stdenv's fixup strips debug info, which would undo a profile that
    # asks for it.
    keepsDebug = profiles.hasDebug profile;

    # The `--extern` and search flags for the dependencies. With
    # `viaMetadata`, a pipelined crate is only read for its metadata.
    dependencyFlags = viaMetadata: let
      metadataOf = crate: viaMetadata && crate.pipelined;
    in
      concatMap (extern: [
        "--extern"
        "${extern.name}=${
          if metadataOf extern.crate
          then extern.crate.metadataPath
          else extern.crate.externPath
        }"
      ])
      externs
      ++ concatMap (crate: [
        "-L"
        "dependency=${
          if metadataOf crate
          then crate.metadataOnly
          else crate.lib
        }/lib"
      ])
      found;

    flags = {
      platform = [
        "--target"
        toolchain.triple
      ];

      profile = profiles.flagsFor {
        settings = profile;
        linked = linkKind != "rlib" && kind != "custom-build";
        canLto = lib.all (type: lib.elem type ["bin" "cdylib" "dylib" "staticlib"]) crateTypes;
        canAbort = canAbort && !test;
      };

      # From the widest setting to the narrowest: the toolchain, then this
      # crate.
      rustflags =
        toolchain.rustflags
        ++ rustflags
        ++ optionals (toolchain.linker != null) [
          "-C"
          "linker=${toolchain.linker}"
        ];

      paths =
        # Keeps the source's store path out of the output, so a binary holds
        # no reference to crate sources. A member gets its workspace path, as
        # `file!()` shows under cargo.
        optionals remapPath [
          "--remap-path-prefix"
          (
            if !isMember
            then "${src}=${package.name}-${package.version}"
            else if package.source.path == "."
            then "${src}/="
            else "${src}=${package.source.path}"
          )
        ]
        # Generated code a crate includes from its build script would hold
        # the script's output, and everything that output references.
        ++ optionals (buildScript != null) [
          "--remap-path-prefix"
          "${buildScript}/out-dir=out-dir"
        ];

      crate =
        # Cargo hides the lints of crates outside the workspace the same way.
        optionals (!isMember) [
          "--cap-lints"
          "allow"
        ]
        ++ concatMap (feature: [
          "--cfg"
          "feature=\"${feature}\""
        ])
        features
        # Cargo declares these on every compile, so rustc's unexpected_cfgs
        # lint expects `test`, `docsrs` and each feature the package has, as
        # `cargo build -v` shows.
        ++ [
          "--check-cfg"
          "cfg(docsrs,test)"
          "--check-cfg"
          "cfg(feature, values(${lib.concatMapStringsSep ", " (feature: ''"${feature}"'') (lib.attrNames (package.features or {}))}))"
        ];

      dependencies = dependencyFlags false;
    };

    env = {
      package =
        packageEnv package src
        // optionalAttrs isMember {CARGO_PRIMARY_PACKAGE = "1";};
      target =
        {CARGO_CRATE_NAME = name;}
        // optionalAttrs (kind == "bin") {CARGO_BIN_NAME = target.name;}
        // optionalAttrs (kind == "test" || kind == "bench") {CARGO_TARGET_TMPDIR = targetTmpdir;};
      toolchain = toolchain.env;
      buildScript = optionalAttrs (buildScript != null) {OUT_DIR = "${buildScript}/out-dir";};
    };

    buildOutput = lib.optionalString (buildScript != null) "${buildScript}/output";
    dependencyBuildOutputs = map (crate: "${crate.buildScript}/output") (
      lib.filter (crate: crate.buildScript != null) found
    );

    # Attributes of the derivation, which its shell code reads as variables.
    attrs = {
      inherit targetName buildOutput dependencyBuildOutputs;
      remapRustSrc = true;
    };
  };

  # A call as `cargo.compileEnv` and a unit's `compileEnv` show it.
  describe = call: {
    inherit (call) rustc driver;
    flagSets = call.flags;
    args = joinFlags call.flags;
    envSets = call.env;
    env = joinEnv call.env;
    setup = setupFor call;
  };

  # Shell code that sets `rustcArgs` to a call's joined flags with what the
  # build scripts printed, for a build outside its unit.
  setupFor = call: ''
    rustcArgs=(${lib.escapeShellArgs (joinFlags call.flags)})
    driver=${call.driver}
    linkKind=${call.linkKind}
    targetName=${lib.escapeShellArg call.targetName}
    remapRustSrc=${lib.optionalString call.attrs.remapRustSrc "1"}
    buildOutput=${lib.escapeShellArg call.buildOutput}
    dependencyBuildOutputs=(${lib.escapeShellArgs call.dependencyBuildOutputs})
    ${applyBuildOutputs}
  '';
}
