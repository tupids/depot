# rustc, building a target or checking it as `cargo check` does.
{lib}: let
  inherit (lib) concatMap optionals;
  compileEnv = import ../compile-env.nix {inherit lib;};
in
  {
    # True checks the target without compiling it, writing only metadata.
    check ? false,
    # The first of a pipelined library's two steps.
    metadataOnly ? false,
  }: environment: let
    inherit (environment) toolchain kind test target crateTypes metadata;

    libraryExample = kind == "example" && !lib.elem "bin" crateTypes;
    fileName =
      if kind == "custom-build"
      then "build-script-build"
      else if test && kind != "test" && kind != "bench"
      then "${kind}-${target.name}"
      else target.name;

    # Where the output goes under `$out`.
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

    # Both steps of a pipelined library run this, so they are the same rustc
    # command. Asking rustc to report the files it writes changes the crate's
    # identity, and a mismatch makes rustc refuse to link. rustc writes the
    # metadata a dependent needs only when it also compiles, so the first
    # step runs the whole command and stops rustc once the metadata is
    # written.
    #
    # The metadata step is always compiled as a pipelined first step, so
    # checkDeterministic can compare it with pipelining off too.
    pipelinedLibrary = (environment.pipelining || metadataOnly) && environment.compilesLibrary && !check;

    output =
      if check
      then [
        "--emit=metadata"
        "--out-dir"
        "clippy"
      ]
      # The finished library has to come with its metadata, as the first
      # step does.
      else
        optionals pipelinedLibrary ["--emit=metadata,link"]
        ++ (
          if kind == "lib" && !test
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
          ]
        );
  in
    environment
    // rec {
      driver = "rustc";
      # The package that has `driver`.
      inherit (toolchain) rustc;
      nativeBuildInputs = [rustc];

      inherit directory;

      # What this call is, for an override that should only change some of a
      # crate's units.
      mode =
        if check
        then "check"
        else if metadataOnly
        then "metadata"
        else if test
        then "test"
        else "build";
      # Added to the derivation's name after the unit's own suffix.
      nameSuffix = "${lib.optionalString check "-check"}${lib.optionalString metadataOnly "-metadata"}";

      flags =
        environment.flags
        // {
          target =
            [
              "--crate-name"
              environment.name
              "${environment.src}/${target.src_path}"
              "--edition"
              target.edition
              "-C"
              "metadata=${metadata}"
            ]
            ++ concatMap (type: [
              "--crate-type"
              type
            ])
            crateTypes
            ++ optionals (test && (target.harness or true)) ["--test"]
            ++ optionals (test && !(target.harness or true)) [
              "--cfg"
              "test"
            ]
            ++ environment.namesProcMacro
            ++ optionals (lib.elem "proc-macro" crateTypes) [
              "-C"
              "prefer-dynamic"
            ];

          # A check only reads what its dependencies declare, as a library
          # that is not linked here does.
          dependencies = environment.dependencyFlags (environment.pipelining && (environment.compilesLibrary || check));
          inherit (environment) lints;
          inherit output;
        };

      env = environment.env // {driver = {};};

      # Shell code that runs the call, once `rustcArgs` and
      # `binaryVariables` are set.
      command = ''
        mkdir -p "$out/${directory}"${lib.optionalString check " clippy"}
        ${
          if pipelinedLibrary
          then import ../watch-compiler.nix {inherit lib metadataOnly;}
          else compileEnv.run
        }
      '';
    }
