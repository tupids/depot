# rustdoc, documenting a target or listing its documentation tests for
# `cargo-nix-doctest` to compile with rustc.
{lib}: let
  inherit (lib) concatMap optionals;
  inherit (import ../names.nix {inherit lib;}) crateName libTarget;
  compileEnv = import ../compile-env.nix {inherit lib;};

  # The pages of one crate, and with `json` its JSON form instead. `linkable`
  # names the crates whose docs will sit next to this one's, and null means
  # every crate it depends on. `flags` go after `rustdocflags`.
  document = {
    linkable ? null,
    json ? false,
    flags ? [],
    rustdocflags,
  }: environment: let
    inherit (environment) toolchain kind target name;

    # rustdoc links to another crate's pages only if their directory is
    # there when it runs. Empty ones stand in for the crates that will be.
    placeholders = optionals (!json) (lib.unique (
      lib.filter (other: other != name && (linkable == null || lib.elem other linkable)) (
        map (crate: crateName (libTarget crate.package).name) environment.found
      )
    ));
  in
    environment
    // {
      driver = "rustdoc";
      # The package that has `driver`.
      rustc = toolchain.rustdoc;
      nativeBuildInputs = [toolchain.rustdoc];
      linkKind = "doc";
      mode = "doc";
      nameSuffix = "-doc${lib.optionalString json "-json"}";

      flags =
        environment.flags
        // {
          # rustdoc's options for writing one crate's pages, plus a
          # description of what it adds to the shared pages. The
          # descriptions are merged at the end, so each crate is documented
          # alone. These options are not stable yet.
          target =
            [
              "-Zunstable-options"
              "--crate-name"
              name
              "${environment.src}/${target.src_path}"
              "--edition"
              target.edition
              "--crate-version"
              environment.package.version
            ]
            ++ concatMap (type: [
              "--crate-type"
              type
            ]) (
              if kind == "lib"
              then target.crate_types
              else ["bin"]
            )
            ++ environment.namesProcMacro
            # A binary has no public items, so cargo documents its private ones.
            ++ optionals (kind != "lib") ["--document-private-items"];
          profile = [];
          rustflags = toolchain.rustdocflags ++ rustdocflags ++ flags;
          # rustdoc writes no code, so no path reaches the output.
          paths = [];
          dependencies = environment.dependencyFlags environment.pipelining;
          # The JSON form of a crate's documentation is one file, with no
          # pages shared between crates to merge.
          output =
            [
              "-o"
              "${placeholder "out"}/doc"
            ]
            ++ (
              if json
              then ["--output-format=json"]
              else [
                "--write-doc-meta-dir"
                "${placeholder "out"}/meta"
              ]
            );
        };

      # Lets a stable rustdoc take its unstable options.
      env = environment.env // {driver = {RUSTC_BOOTSTRAP = "1";};};

      attrs =
        environment.attrs
        // {
          remapRustSrc = false;
          docPlaceholders = placeholders;
        };

      command = ''
        mkdir -p "$out/doc"
        for crate in "''${docPlaceholders[@]}"; do
          mkdir -p "$out/doc/$crate"
        done

        ${compileEnv.run}
        for crate in "''${docPlaceholders[@]}"; do
          rmdir --ignore-fail-on-non-empty "$out/doc/$crate"
        done
      '';
    };

  # The documentation tests of a library. rustdoc lists them as JSON, and
  # `tool`, `cargo-nix-doctest`, compiles each with rustc and the call's
  # flags. Those name no crate and have no output, since the tool adds them
  # for each test.
  doctests = {tool}: environment: let
    inherit (environment) toolchain target name;
  in
    environment
    // {
      # The program the flags are for.
      driver = "rustc";
      # rustdoc lists the tests, and its toolchain has rustc too.
      rustc = toolchain.rustdoc;
      nativeBuildInputs = [toolchain.rustdoc tool];
      mode = "doctest";
      nameSuffix = "";
      env = environment.env // {driver = {};};

      # rustdoc names each test by the source path, so the path is relative
      # to the package, as the names under cargo are.
      attrs =
        environment.attrs
        // {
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
            ++ environment.namesProcMacro
            ++ environment.flags.dependencies;
        };

      command = ''
        mkdir -p "$out/tests"
        # rustdoc reads the crate under the same conditions it was compiled
        # with, which a build script can add to.
        conditions=()
        for ((index = 0; index < ''${#rustcArgs[@]}; index++)); do
          if [[ ''${rustcArgs[index]} == --cfg || ''${rustcArgs[index]} == --check-cfg ]]; then
            conditions+=("''${rustcArgs[index]}" "''${rustcArgs[index + 1]}")
          fi
        done

        # The option that lists doctests is not stable yet.
        (cd ${environment.src} && RUSTC_BOOTSTRAP=1 rustdoc "''${doctestArgs[@]}" "''${conditions[@]}") > doctests.json
        cargo-nix-doctest --extracted doctests.json --out-dir "$out" --edition ${target.edition} -- "''${rustcArgs[@]}"
      '';
    };
in
  {
    # Set to document the target, as `document` takes it.
    doc ? null,
    # `cargo-nix-doctest`, set to compile the target's documentation tests.
    doctest ? null,
    rustdocflags ? [],
  }:
    assert lib.assertMsg ((doc == null) != (doctest == null)) "cargo-nix: rustdoc needs one of `doc` and `doctest`.";
      if doc != null
      then document (doc // {inherit rustdocflags;})
      else doctests {tool = doctest;}
