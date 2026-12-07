# A crate: its library, the run of its build script, and `unit` for each of
# its other targets.
{lib}: let
  inherit (lib) optionalAttrs;
  profiles = import ./profile.nix {inherit lib;};
  closure = import ./closure.nix {inherit lib;};
  inherit
    (import ./names.nix {inherit lib;})
    crateName
    libTarget
    targetOfKind
    ;
  rustcUnit = import ./rustc-unit.nix {inherit lib;};
  compileEnv = import ./compile-env.nix {inherit lib;};
  drivers = import ./drivers {inherit lib;};
  targetFiles = import ./target-files.nix {inherit lib;};
  sources = import ./sources.nix {inherit lib;};
  runBuildScript = import ./build-script.nix {inherit lib;};
in
  {
    toolchain,
    # The package's key in Cargo.nix.
    key,
    package,
    src,
    # The workspace's directory as a path, or null when it can only be read
    # by building it. A member's targets are then compiled from their own
    # regions of `src`, copied from this root.
    root ? null,
    # Settings of single targets by `kind/name`, replacing the crate's own:
    # `src` as a fileset, `rustflags`, `rustdocflags`, `profile`, `deps`,
    # `devDeps`, and overrideAttrs functions for every compile (`changes`),
    # test compiles (`testChanges`) and the doctest compile (`doctestChanges`).
    targets ? {},
    features,
    # Lists of { name, crate } for each dependency kind.
    deps,
    buildDeps ? [],
    devDeps ? [],
    isMember ? false,
    # Functions applied with overrideAttrs to every derivation that runs the
    # compiler on one of the crate's targets, and to the derivation that
    # runs the build script.
    unitOverrides ? [],
    buildScriptOverrides ? [],
    # Functions applied with overrideAttrs to the compile of its build script.
    scriptOverrides ? [],
    # Profile settings for the crate and for its build script, which is
    # always on the host side.
    profile ?
      profiles.settingsFor {
        profiles = {};
        name = "release";
        inherit package isMember;
        isHost = false;
      },
    buildScriptProfile ? profile,
    canAbort ? false,
    # Extra rustc flags for this crate alone, and extra rustdoc arguments
    # for its documentation.
    rustflags ? [],
    rustdocflags ? [],
    remapPath ? true,
    pipelining ? false,
  }: let
    target = libTarget package;
    scriptTarget = targetOfKind "custom-build" package;
    idOf = target: "${target.kind}/${target.name}";
    settingsOf = target:
      {
        inherit rustflags rustdocflags profile deps devDeps;
        changes = [];
        testChanges = [];
        doctestChanges = [];
      }
      // removeAttrs (targets.${idOf target} or {}) ["src"];
    libSettings =
      if target == null
      then
        settingsOf {
          kind = "";
          name = "";
        }
      else settingsOf target;
    isProcMacro = target != null && lib.elem "proc-macro" target.crate_types;
    override = lib.foldl' (drv: change: drv.overrideAttrs change);
    lints = package.lints or [];

    # The hashes below take the profile as the flags it gives the library,
    # as compile-env.nix works them out. Settings that only reach a linked
    # target, such as `lto`, would otherwise split one library build in two.
    libraryTypes =
      if target == null
      then []
      else target.crate_types;
    libraryProfile = profiles.flagsFor {
      settings = libSettings.profile;
      linked = lib.elem "cdylib" libraryTypes;
      canLto = libraryTypes != [] && lib.all (type: lib.elem type ["bin" "cdylib" "dylib" "staticlib"]) libraryTypes;
      inherit canAbort;
    };

    # Identifies this exact build of the crate to rustc. Nothing about the
    # workspace goes in, so another workspace resolving the crate the same
    # way gets the same derivation.
    metadata = lib.substring 0 16 (
      builtins.hashString "sha256" (
        builtins.toJSON {
          inherit (package) name version;
          source = removeAttrs package.source ["path"];
          inherit features;
          profile = libraryProfile;
          inherit (libSettings) rustflags;
          inherit (toolchain) triple;
          toolchainFlags = toolchain.rustflags;
          deps = map (extern: extern.crate.metadata) (libSettings.deps ++ buildDeps);
        }
      )
    );

    # The build script is compiled for the build machine, with its own
    # profile, against its build-dependencies only. So it leaves out the
    # platform the package is built for, and a package built for both sides
    # with the same features compiles its script once, as under cargo.
    scriptMetadata = lib.substring 0 16 (
      builtins.hashString "sha256" (
        builtins.toJSON {
          inherit (package) name version;
          source = removeAttrs package.source ["path"];
          inherit features;
          profile = profiles.flagsFor {
            settings = buildScriptProfile;
            linked = false;
            canLto = false;
            canAbort = false;
          };
          inherit (toolchain.host) triple;
          toolchainFlags = toolchain.host.rustflags;
          deps = map (extern: extern.crate.metadata) buildDeps;
        }
      )
    );

    # A member's target sees only its own files. Fetched packages are kept
    # whole, as published, and so is a source only a build can produce. A
    # source rooted at a directory with a Cargo.toml is that crate's own
    # directory, and any other is laid out as in the workspace.
    layoutOf = from: let
      files = sources.filesOf from;
      origin = sources.pathOf from;
      own = origin != null && builtins.pathExists (origin + "/Cargo.toml");
      nested = package.source.path or "." != ".";
    in
      if !isMember || files == null || (!own && root == null)
      then null
      else {
        inherit files;
        root =
          if own
          then origin
          else root;
        directory =
          if own
          then origin
          else if nested
          then root + "/${package.source.path}"
          else root;
        suffix = lib.optionalString (!own && nested) "/${package.source.path}";
      };
    regionsOf = from: let
      layout = layoutOf from;
    in
      if layout == null
      then null
      else
        targetFiles {
          inherit (layout) files directory;
          inherit package;
        };
    layout = layoutOf src;
    regions = regionsOf src;
    filesOf = id: region: targets.${id}.src or region;
    copy = fileset: "${lib.fileset.toSource {
      inherit (layout) root;
      inherit fileset;
    }}${layout.suffix}";
    copies =
      if regions == null
      then null
      else lib.mapAttrs (id: region: copy (filesOf id region)) regions;
    sourceOf = target:
      if copies == null
      then src
      else copies.${idOf target};

    # Tests run from the package's directory, holding every target's files.
    runSource =
      if regions == null
      then src
      else copy (lib.fileset.unions (lib.mapAttrsToList filesOf regions));

    # The script is compiled for the build machine, and still told about
    # the platform the package is being built for when it runs.
    buildScript =
      if scriptTarget == null
      then null
      else
        override (runBuildScript {
          inherit
            toolchain
            package
            features
            profile
            ;
          src = sourceOf scriptTarget;
          script = let
            call = drivers.rustc {} (compileEnv.make {
              src = sourceOf scriptTarget;
              inherit
                package
                features
                isMember
                ;
              inherit remapPath;
              metadata = scriptMetadata;
              toolchain = toolchain.host;
              profile = buildScriptProfile;
              target = scriptTarget;
              kind = "custom-build";
              externs = buildDeps;
            });
          in
            override (rustcUnit {
              name = "${package.name}-${package.version}-build-script${call.nameSuffix}";
              inherit call;
            })
            scriptOverrides;
          dependencyLinks = lib.listToAttrs (
            map (extern: lib.nameValuePair extern.crate.package.links "${extern.crate.buildScript}/output") (
              lib.filter (extern: extern.crate.package ? links && extern.crate.buildScript != null) libSettings.deps
            )
          );
        })
        buildScriptOverrides;

    # The call a unit makes, from what `unit` takes but its `suffix` and
    # `binaries`. The driver's own arguments choose it, and the rest make the
    # environment it runs in.
    callOf = args: let
      settings = settingsOf args.target;
      driverArguments = ["clippy" "clippyConfig" "check" "doc" "doctest" "metadataOnly"];
      environment = compileEnv.make (
        {
          inherit
            toolchain
            package
            features
            metadata
            isMember
            buildScript
            lints
            canAbort
            remapPath
            pipelining
            ;
          inherit (settings) profile rustflags;
        }
        // removeAttrs args (["suffix" "binaries"] ++ driverArguments)
        // {src = sourceOf args.target;}
      );
      driver =
        if args.doc or null != null || args.doctest or null != null
        then
          drivers.rustdoc {
            doc = args.doc or null;
            doctest = args.doctest or null;
            inherit (settings) rustdocflags;
          }
        else if args.clippy or null != null
        then
          drivers.clippy {
            flags = args.clippy;
            config = args.clippyConfig or null;
          }
        else
          drivers.rustc {
            check = args.check or false;
            metadataOnly = args.metadataOnly or false;
          };
    in
      driver environment;

    unit = args: let
      settings = settingsOf args.target;
      isDoctest = args.doctest or null != null;
      call = callOf args;
    in
      override (rustcUnit {
        name = "${package.name}-${package.version}${args.suffix or ""}${call.nameSuffix}";
        inherit call;
        binaries = args.binaries or {};
      }) (
        unitOverrides
        ++ settings.changes
        ++ (
          if isDoctest
          then settings.doctestChanges
          else lib.optionals (args.test or false) settings.testChanges
        )
      );

    transitive = closure libSettings.deps;

    library = unit {
      inherit target transitive;
      kind = "lib";
      externs = libSettings.deps;
    };

    # Only a plain Rust library can be compiled against before its code
    # exists. A proc-macro is run, and a library for another language is
    # linked.
    pipelinable =
      target
      != null
      && !isProcMacro
      && !lib.any (type: lib.elem type target.crate_types) [
        "cdylib"
        "staticlib"
        "dylib"
      ];
    pipelined = pipelining && pipelinable;
    metadataOnly = unit {
      inherit target transitive;
      kind = "lib";
      externs = libSettings.deps;
      metadataOnly = true;
    };

    extension =
      if isProcMacro
      then toolchain.pkgs.stdenv.hostPlatform.extensions.sharedLibrary
      else ".rlib";

    # The package's own lib is a dependency of its other targets.
    own = lib.optional (target != null) {
      name = crateName target.name;
      crate = self;
    };

    # A dev-dependency can repeat a normal dependency with more features.
    withDev = settings:
      lib.attrValues (
        lib.listToAttrs (map (extern: lib.nameValuePair extern.name extern) (settings.deps ++ settings.devDeps))
      );

    binaries = lib.listToAttrs (
      map
      (
        bin:
          lib.nameValuePair bin.name "${info.unit {target = bin;}}/bin/${bin.name}${toolchain.executableSuffix}"
      )
      (
        lib.filter (bin: bin.kind == "bin" && lib.all (feature: lib.elem feature features) (bin.required_features or [])) package.targets
      )
    );

    info = {
      inherit
        key
        package
        src
        features
        metadata
        isProcMacro
        buildScript
        buildDeps
        devDeps
        regionsOf
        runSource
        ;
      # What it links: its lib's dependencies.
      inherit (libSettings) deps;
      lib = library;
      inherit pipelinable pipelined metadataOnly;
      # What it is compiled with, for the crates module's base values.
      settings = {
        inherit
          src
          rustflags
          rustdocflags
          profile
          buildScriptProfile
          deps
          buildDeps
          devDeps
          ;
      };
      metadataPath = "${metadataOnly}/lib/lib${crateName target.name}-${metadata}.rmeta";
      externPath = "${library}/lib/lib${crateName target.name}-${metadata}${extension}";
      inherit transitive;

      # Builds one cargo target of the package. `test` compiles it as a
      # test harness, and `clippy` checks it instead of building it.
      unit = arguments: unit (unitArguments arguments);

      # The call that `unit` with the same arguments makes, without building
      # anything.
      call = arguments: callOf (unitArguments arguments);
    };

    # What `unit` is given for one cargo target of the package.
    unitArguments = {
      target,
      test ? false,
      clippy ? null,
      clippyConfig ? null,
      check ? false,
      doc ? null,
      doctest ? null,
    }: let
      inherit (target) kind;
      isTest = kind == "test" || kind == "bench";
      isDoctest = doctest != null;
    in
      {
        inherit
          target
          kind
          clippy
          check
          doc
          doctest
          ;
        # Doctests link like a test, against the lib and with the
        # dev-dependencies.
        test = test || isTest || isDoctest;
        suffix =
          if isDoctest
          then "-doctest"
          else "${lib.optionalString (test && !isTest) "-test"}-${kind}-${target.name}";
        externs =
          (
            if test || isTest || isDoctest || kind == "example"
            then withDev (settingsOf target)
            else (settingsOf target).deps
          )
          ++ lib.optionals (kind != "lib" || isDoctest) own;

        # Integration tests and benches find the package's binaries
        # through these, as with cargo.
        binaries = optionalAttrs isTest binaries;
      }
      // optionalAttrs (clippyConfig != null) {inherit clippyConfig;};

    self =
      if target == null
      then info
      else library // info;
  in
    self
