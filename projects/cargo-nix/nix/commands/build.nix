# `cargo build`: compiles the selected targets and installs them.
{
  lib,
  resolved,
  unitsFor,
  join,
  derivationArguments,
  libTarget,
  crateName,
  ...
}: args: let
  inherit (resolved args "build") crates toolchain;
  units = unitsFor {
    inherit crates args;
    verb = "build";
  };

  # A library for another language is installed without the hash rustc put in
  # its file name.
  installLibrary = crate: let
    library = libTarget crate.package;
    installable = lib.subtractLists ["lib" "rlib" "proc-macro"] (library.crate_types or []);
  in
    lib.optionalString (units.${crate.package.name}.lib != null && installable != []) ''
      mkdir -p $out/lib
      for file in ${crate.lib}/lib/*; do
        case "$file" in
          *.rlib) ;;
          *) ln -s "$file" "$out/lib/lib${crateName library.name}.''${file##*.}" ;;
        esac
      done
    '';

  only = lib.head crates;

  # A crate's license is an SPDX expression, such as `MIT OR Apache-2.0` or
  # the older `MIT/Apache-2.0`. Each id nixpkgs knows becomes its license.
  # shortcut: an id nixpkgs does not know is left out, and the expression's
  # operators are not kept, only the licenses it names.
  licenses = lib.filter (license: license != null) (
    map (id: lib.getLicenseFromSpdxIdOr id null) (
      lib.filter (word: word != "" && !lib.elem word ["OR" "AND" "WITH"]) (
        lib.splitString " " (lib.replaceStrings ["/" "(" ")"] [" " " " " "] (only.package.license or ""))
      )
    )
  );

  # What Cargo.toml says about the package, for a build of one package.
  # Arguments given in `meta` win.
  packageMeta = let
    package = only.package;
  in
    lib.optionalAttrs (package ? description) {inherit (package) description;}
    // lib.optionalAttrs (package ? homepage || package ? repository) {
      homepage = package.homepage or package.repository;
    }
    // lib.optionalAttrs (licenses != []) {
      license =
        if lib.length licenses == 1
        then lib.head licenses
        else licenses;
    };

  # The binary `nix run` starts, picked as `cargo run` picks one: the
  # package's `default-run`, or the only binary built. With several and no
  # `default-run`, cargo refuses, and none is picked.
  mainProgram = let
    bins = lib.attrNames units.${only.package.name}.bins;
    defaultRun = only.package.default_run or null;
    chosen =
      if defaultRun != null && lib.elem defaultRun bins
      then defaultRun
      else if lib.length bins == 1
      then lib.head bins
      else null;
  in
    if lib.length crates == 1 && chosen != null
    then chosen + toolchain.executableSuffix
    else null;
in
  derivationArguments "build" args ((join {
      inherit
        toolchain
        crates
        args
        units
        ;
      # A plain Rust lib is built as a check and is not installed.
      script =
        ''
          mkdir -p $out
          for unit in $units; do
            for directory in bin tests benches examples; do
              if [[ -d $unit/$directory ]]; then
                mkdir -p $out/$directory
                ln -s $unit/$directory/* $out/$directory/
              fi
            done
          done
        ''
        + lib.concatMapStrings installLibrary crates;
    }).overrideAttrs (old: {
      meta =
        (old.meta or {})
        // lib.optionalAttrs (lib.length crates == 1) packageMeta
        // lib.optionalAttrs (mainProgram != null) {inherit mainProgram;};
    }))
