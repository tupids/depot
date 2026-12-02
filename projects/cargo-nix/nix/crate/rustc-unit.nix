# One rustc invocation, as one derivation.
{lib}: let
  inherit (lib) concatMap optionals optionalAttrs;
  profiles = import ./profile.nix {inherit lib;};
  packageEnv = import ./package-env.nix {inherit lib;};
  closure = import ./closure.nix {inherit lib;};
  inherit
    (import ./names.nix {inherit lib;})
    crateName
    libTarget
    targetTmpdir
    ;

  # Applies what a build script printed to the rustc command line. Search
  # paths from every dependency are needed to link. The rest is for the
  # package's own targets only, as in cargo.
  readBuildOutput = builtins.readFile ./read-build-output.sh;
in
  {
    toolchain,
    package,
    src,
    target,
    # "lib", "bin", "test", "bench", "example" or "custom-build".
    kind,
    # True compiles the target as a test harness.
    test ? false,
    # Set for a unit that is not the plain build of its target.
    suffix ? "",
    features,
    externs,
    # The crates rustc locates for `externs`, given when the caller has them.
    transitive ? closure externs,
    metadata,
    isMember,
    # The derivation that ran the package's build script, if it has one.
    buildScript ? null,
    lints ? [],
    # Clippy flags. A list turns the unit into a clippy check.
    clippy ? null,
    # The directory holding the clippy.toml clippy finds for the crate, or
    # null.
    clippyConfig ? null,
    # True checks the target with rustc, as `cargo check`, without
    # compiling it.
    check ? false,
    # Paths of the package's binaries, by bin name.
    binaries ? {},
    # The profile settings that apply to this crate.
    profile,
    canAbort ? false,
    # Extra flags for this crate alone.
    rustflags ? [],
    rustdocflags ? [],
    # False leaves the source's real store path in the output.
    remapPath ? true,
    # True when the workspace builds libraries in two steps.
    pipelining ? false,
    # Stops the compiler once the crate's metadata is written, which is all a
    # dependent needs to start. Cargo starts dependents at that moment within
    # one rustc run. A derivation cannot hand over a file early, so this is a
    # second derivation running the identical command.
    metadataOnly ? false,
    # Set to document the target with rustdoc instead of compiling it.
    # `linkable` names the crates whose docs will sit next to this one's,
    # and null means every crate it depends on.
    doc ? null,
    # `cargo-nix-doctest`. Set to compile the target's documentation tests
    # into test executables instead of compiling the target.
    doctest ? null,
  }: let
    inherit (toolchain) pkgs;
    isDoc = doc != null;
    isDoctest = doctest != null;
    asJson = doc.json or false;
    name =
      if kind == "custom-build"
      then "build_script_build"
      else crateName target.name;
    # An example can be a library too, with crate types of its own.
    crateTypes =
      if (kind == "lib" || kind == "example") && !test
      then target.crate_types
      else ["bin"];
    libraryExample = kind == "example" && !lib.elem "bin" crateTypes;
    isProcMacro = lib.elem "proc-macro" crateTypes;
    linkKind =
      if isDoc
      then "doc"
      else if kind == "bench"
      then "bench"
      else if test
      then "test"
      else if kind != "lib"
      then kind
      else if lib.elem "cdylib" crateTypes
      then "cdylib"
      else "rlib";
    directory =
      {
        lib = "lib";
        bin = "bin";
        custom-build = "bin";
        test = "tests";
        bench = "benches";
        example = "examples";
      }
    .${
        if test && kind != "bench"
        then "test"
        else kind
      };
    fileName =
      if kind == "custom-build"
      then "build-script-build"
      else if test && kind != "test" && kind != "bench"
      then "${kind}-${target.name}"
      else target.name;
    checking = clippy != null || check;
    output =
      if checking
      then [
        "--emit=metadata"
        "--out-dir"
        "clippy"
      ]
      else if kind == "lib" && !test
      then [
        "--out-dir"
        "${placeholder "out"}/lib"
        "-C"
        "extra-filename=-${metadata}"
      ]
      # rustc names the file for the crate type, as cargo leaves it.
      else if libraryExample
      then [
        "--out-dir"
        "${placeholder "out"}/examples"
      ]
      else [
        "-o"
        "${placeholder "out"}/${directory}/${fileName}${toolchain.executableSuffix}"
      ];
    found = lib.attrValues transitive;

    featureFlags =
      concatMap (feature: [
        "--cfg"
        "feature=\"${feature}\""
      ])
      features;
    # Cargo declares these on every compile, so rustc's unexpected_cfgs lint
    # expects `test`, `docsrs` and each feature the package has, as `cargo
    # build -v` shows.
    checkCfgFlags = [
      "--check-cfg"
      "cfg(docsrs,test)"
      "--check-cfg"
      "cfg(feature, values(${lib.concatMapStringsSep ", " (feature: ''"${feature}"'') (lib.attrNames (package.features or {}))}))"
    ];
    # A library that is not linked here, a clippy run and rustdoc only read
    # what their dependencies declare. Anything linked needs their code,
    # including a dylib or staticlib, which rustc writes beside an rlib.
    compilesLibrary = kind == "lib" && !test && lib.all (type: lib.elem type ["lib" "rlib"]) crateTypes;
    readsMetadata = pipelining && (compilesLibrary || checking || isDoc);
    viaMetadata = crate: readsMetadata && crate.pipelined;

    externFlags =
      concatMap (extern: [
        "--extern"
        "${extern.name}=${
          if viaMetadata extern.crate
          then extern.crate.metadataPath
          else extern.crate.externPath
        }"
      ])
      externs;
    searchFlags =
      concatMap (crate: [
        "-L"
        "dependency=${
          if viaMetadata crate
          then crate.metadataOnly
          else crate.lib
        }/lib"
      ])
      found;

    # rustdoc writes one crate's pages, plus a description of what it adds to
    # the shared pages. The descriptions are merged at the end, so each crate
    # is documented alone. These options are not stable yet.
    docArgs =
      [
        "-Zunstable-options"
        "--crate-name"
        name
        "${src}/${target.src_path}"
        "--edition"
        target.edition
        "--target"
        toolchain.triple
        "--crate-version"
        package.version
        "-o"
        "${placeholder "out"}/doc"
      ]
      # The JSON form of a crate's documentation is one file, with no pages
      # shared between crates to merge.
      ++ (
        if asJson
        then ["--output-format=json"]
        else [
          "--write-doc-meta-dir"
          "${placeholder "out"}/meta"
        ]
      )
      ++ concatMap (type: [
        "--crate-type"
        type
      ]) (
        if kind == "lib"
        then target.crate_types
        else ["bin"]
      )
      ++ optionals (!isMember) [
        "--cap-lints"
        "allow"
      ]
      ++ optionals (lib.elem "proc-macro" target.crate_types) [
        "--extern"
        "proc_macro"
      ]
      # A binary has no public items, so cargo documents its private ones.
      ++ optionals (kind != "lib") ["--document-private-items"]
      ++ featureFlags
      ++ checkCfgFlags
      ++ externFlags
      ++ searchFlags
      # From the widest setting to the narrowest: the toolchain, this crate,
      # then the call.
      ++ toolchain.rustdocflags
      ++ rustdocflags
      ++ doc.flags;

    # rustdoc links to another crate's pages only if their directory is
    # there when it runs. Empty ones stand in for the crates that will be.
    docPlaceholders = lib.optionals (!asJson) (lib.unique (
      lib.filter (other: other != name && (doc.linkable == null || lib.elem other doc.linkable)) (
        map (crate: crateName (libTarget crate.package).name) found
      )
    ));

    # rustdoc lists the crate's doctests as JSON for `cargo-nix-doctest` to
    # compile. It names each test by this path, so the path is relative to
    # the package, as the names under cargo are.
    doctestArgs =
      [
        "-Zunstable-options"
        "--test"
        "--output-format=doctest"
        "--crate-name"
        name
        target.src_path
        "--edition"
        target.edition
        "--target"
        toolchain.triple
      ]
      ++ concatMap (type: [
        "--crate-type"
        type
      ])
      target.crate_types
      ++ optionals (lib.elem "proc-macro" target.crate_types) [
        "--extern"
        "proc_macro"
      ]
      ++ externFlags
      ++ searchFlags;

    # Both steps of a pipelined library run this, so they are the same rustc
    # command. Asking rustc to report the files it writes changes the crate's
    # identity, and a mismatch makes rustc refuse to link.
    #
    # rustc reports each file as JSON on standard error. The metadata is
    # complete once reported, so the first step stops the compiler there.
    # The metadata step is always compiled as a pipelined first step, so
    # checkDeterministic can compare it with pipelining off too.
    pipelinedLibrary = (pipelining || metadataOnly) && compilesLibrary && !checking && !isDoc;
    watchCompiler = import ./watch-compiler.nix {inherit lib metadataOnly;};
  in
    pkgs.stdenv.mkDerivation {
      name = "${package.name}-${package.version}${suffix}${lib.optionalString (clippy != null) "-clippy"}${lib.optionalString check "-check"}${lib.optionalString isDoc "-doc"}${lib.optionalString asJson "-json"}${lib.optionalString metadataOnly "-metadata"}";
      __structuredAttrs = true;

      nativeBuildInputs =
        [
          (
            if clippy != null
            then toolchain.clippy
            else toolchain.rustc
          )
        ]
        ++ optionals isDoctest [doctest];

      env =
        packageEnv package src
        // {
          CARGO_CRATE_NAME = name;
        }
        // optionalAttrs (kind == "bin") {CARGO_BIN_NAME = target.name;}
        // optionalAttrs isMember {CARGO_PRIMARY_PACKAGE = "1";}
        // toolchain.env
        // optionalAttrs (clippy != null && clippyConfig != null) {CLIPPY_CONF_DIR = clippyConfig;}
        // optionalAttrs (buildScript != null) {OUT_DIR = "${buildScript}/out-dir";}
        // optionalAttrs (kind == "test" || kind == "bench") {CARGO_TARGET_TMPDIR = targetTmpdir;}
        # Lets a stable rustdoc take its unstable options.
        // optionalAttrs isDoc {RUSTC_BOOTSTRAP = "1";};

      inherit linkKind binaries;

      # What this unit is, for an override that should only change some of a
      # crate's units.
      unitMode =
        if isDoctest
        then "doctest"
        else if isDoc
        then "doc"
        else if clippy != null
        then "clippy"
        else if check
        then "check"
        else if metadataOnly
        then "metadata"
        else if test
        then "test"
        else "build";
      targetKind = kind;
      docPlaceholders = optionals isDoc docPlaceholders;
      doctestArgs = optionals isDoctest doctestArgs;
      targetName = target.name;
      driver =
        if isDoc
        then "rustdoc"
        else if clippy != null
        then "clippy-driver"
        else "rustc";
      remapRustSrc = !isDoc;
      buildOutput = lib.optionalString (buildScript != null) "${buildScript}/output";
      dependencyBuildOutputs = map (crate: "${crate.buildScript}/output") (
        lib.filter (crate: crate.buildScript != null) found
      );

      rustcArgs =
        if isDoc
        then docArgs
        else
          # A doctest is a crate of its own compiled against this one, so
          # what names and shapes the target is left to `cargo-nix-doctest`.
          optionals (!isDoctest) [
            "--crate-name"
            name
            "${src}/${target.src_path}"
            "--edition"
            target.edition
          ]
          ++ [
            "--target"
            toolchain.triple
          ]
          ++ optionals (!isDoctest) [
            "-C"
            "metadata=${metadata}"
          ]
          # Keeps the source's store path out of the output, so a binary holds no
          # reference to crate sources. A member gets its workspace path, as
          # `file!()` shows under cargo.
          ++ optionals remapPath [
            "--remap-path-prefix"
            (
              if !isMember
              then "${src}=${package.name}-${package.version}"
              else if package.source.path == "."
              then "${src}/="
              else "${src}=${package.source.path}"
            )
          ]
          # Generated code a crate includes from its build script would hold the
          # script's output, and everything that output references.
          ++ optionals (buildScript != null) [
            "--remap-path-prefix"
            "${buildScript}/out-dir=out-dir"
          ]
          # Cargo hides the lints of crates outside the workspace the same way.
          ++ optionals (!isMember) [
            "--cap-lints"
            "allow"
          ]
          ++ optionals (!isDoctest) (
            concatMap (type: [
              "--crate-type"
              type
            ])
            crateTypes
            ++ optionals (test && (target.harness or true)) ["--test"]
            ++ optionals (test && !(target.harness or true)) [
              "--cfg"
              "test"
            ]
            # The `proc_macro` crate is not in the prelude. Cargo names it for a
            # proc-macro target however it is compiled, including as its own tests.
            ++ optionals (lib.elem "proc-macro" target.crate_types) [
              "--extern"
              "proc_macro"
            ]
            ++ optionals isProcMacro [
              "-C"
              "prefer-dynamic"
            ]
          )
          ++ profiles.flagsFor {
            settings = profile;
            linked = linkKind != "rlib" && kind != "custom-build";
            canLto = lib.all (type: lib.elem type ["bin" "cdylib" "dylib" "staticlib"]) crateTypes;
            canAbort = canAbort && !test;
          }
          ++ toolchain.rustflags
          ++ rustflags
          ++ optionals (toolchain.linker != null) [
            "-C"
            "linker=${toolchain.linker}"
          ]
          ++ featureFlags
          ++ checkCfgFlags
          ++ externFlags
          ++ searchFlags
          ++ optionals (!isDoctest) (
            lints
            # The finished library has to come with its metadata, as the first
            # step does.
            ++ optionals pipelinedLibrary ["--emit=metadata,link"]
            ++ output
            ++ lib.optionals (clippy != null) clippy
          );

      # Fixup is for what gets installed. Stripping an rlib would damage the
      # metadata rustc reads from it.
      phases =
        [
          "buildPhase"
        ]
        ++ optionals (linkKind != "rlib" && linkKind != "doc" && kind != "custom-build") ["fixupPhase"];

      # stdenv's fixup strips debug info, which would undo a profile that
      # asks for it.
      dontStrip = profiles.hasDebug profile;

      buildPhase = ''
        runHook preBuild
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

        # A bin name can contain a hyphen, which a shell variable cannot, so
        # these go to rustc through env.
        binaryVariables=()
        for binary in "''${!binaries[@]}"; do
          binaryVariables+=("CARGO_BIN_EXE_$binary=''${binaries[$binary]}")
        done

        mkdir -p ${
          if isDoc
          then ''"$out/doc"''
          else ''"$out/${directory}" clippy''
        }
        for crate in "''${docPlaceholders[@]}"; do
          mkdir -p "$out/doc/$crate"
        done

        ${
          if isDoctest
          then ''
            # rustdoc reads the crate under the same conditions it was
            # compiled with, which a build script can add to.
            conditions=()
            for ((index = 0; index < ''${#rustcArgs[@]}; index++)); do
              if [[ ''${rustcArgs[index]} == --cfg || ''${rustcArgs[index]} == --check-cfg ]]; then
                conditions+=("''${rustcArgs[index]}" "''${rustcArgs[index + 1]}")
              fi
            done

            # The option that lists doctests is not stable yet.
            (cd ${src} && RUSTC_BOOTSTRAP=1 rustdoc "''${doctestArgs[@]}" "''${conditions[@]}") > doctests.json
            cargo-nix-doctest --extracted doctests.json --out-dir "$out" --edition ${target.edition} -- "''${rustcArgs[@]}"
          ''
          else if pipelinedLibrary
          then watchCompiler
          else ''env "''${binaryVariables[@]}" "$driver" "''${rustcArgs[@]}"''
        }

        for crate in "''${docPlaceholders[@]}"; do
          rmdir --ignore-fail-on-non-empty "$out/doc/$crate"
        done
        runHook postBuild
      '';
    }
