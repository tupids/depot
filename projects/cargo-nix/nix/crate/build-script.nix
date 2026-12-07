# Runs a compiled build script the way cargo does and keeps what it printed.
{lib}: let
  inherit (lib) optionalAttrs;
  profiles = import ./profile.nix {inherit lib;};
  packageEnv = import ./package-env.nix {inherit lib;};
  inherit (import ./names.nix {inherit lib;}) envName;
in
  {
    toolchain,
    package,
    src,
    features,
    script,
    # Maps the `links` name of each direct dependency to its build output.
    dependencyLinks,
    # The profile settings of the crate the script is for.
    profile,
  }:
    toolchain.pkgs.stdenv.mkDerivation {
      name = "${package.name}-${package.version}-build-script-run";
      __structuredAttrs = true;

      nativeBuildInputs = [toolchain.rustc];

      env =
        packageEnv package src
        // toolchain.env
        // {
          TARGET = toolchain.triple;
          HOST = toolchain.host.triple;
          PROFILE = profiles.buildScriptProfile profile;
          OPT_LEVEL = toString profile.opt-level;
          DEBUG = lib.boolToString (profiles.hasDebug profile);
          RUSTC = "${toolchain.rustc}/bin/rustc";
          RUSTDOC = "${toolchain.rustdoc}/bin/rustdoc";
          # Cargo separates the target's rustflags with the unit separator.
          CARGO_ENCODED_RUSTFLAGS = lib.concatStringsSep (builtins.fromJSON ''"\u001f"'') toolchain.rustflags;
        }
        // optionalAttrs (package ? links) {CARGO_MANIFEST_LINKS = package.links;}
        // optionalAttrs (toolchain.linker != null) {RUSTC_LINKER = toolchain.linker;}
        // lib.listToAttrs (map (feature: lib.nameValuePair "CARGO_FEATURE_${envName feature}" "1") features);

      # stdenv's setup script uses `script` as a variable of its own.
      buildScriptBinary = script;
      inherit dependencyLinks;

      phases = ["buildPhase"];

      buildPhase = ''
        runHook preBuild
        mkdir -p "$out/out-dir"
        export OUT_DIR=$out/out-dir
        export NUM_JOBS=$NIX_BUILD_CORES

        # Cargo exposes the target's cfg set as CARGO_CFG_*. Values of a key
        # that appears several times are joined with commas. Whether debug
        # assertions are on comes from the crate's profile, as with cargo.
        while IFS= read -r line; do
          key=''${line%%=*}
          variable=CARGO_CFG_''${key^^}
          if [[ $key == debug_assertions ]]; then
            continue
          fi

          if [[ $line != *=* ]]; then
            export "$variable="
            continue
          fi

          value=''${line#*=}
          value=''${value#\"}
          value=''${value%\"}
          if [[ -v $variable ]]; then
            export "$variable=''${!variable},$value"
          else
            export "$variable=$value"
          fi
        done < <(rustc --print cfg --target "$TARGET")
        ${lib.optionalString profile.debug-assertions "export CARGO_CFG_DEBUG_ASSERTIONS="}

        # Metadata printed by the build script of a dependency with a `links`
        # key arrives as DEP_<LINKS>_<KEY>.
        for links in "''${!dependencyLinks[@]}"; do
          while IFS= read -r line; do
            case "$line" in
              cargo::metadata=*) line=''${line#cargo::metadata=} ;;
              cargo::*) continue ;;
              cargo:rustc-* | cargo:rerun-if-* | cargo:warning=* | cargo:error=*) continue ;;
              cargo:*) line=''${line#cargo:} ;;
              *) continue ;;
            esac

            name=''${links^^}
            key=''${line%%=*}
            key=''${key^^}
            export "DEP_''${name//-/_}_''${key//-/_}=''${line#*=}"
          done < "''${dependencyLinks[$links]}"
        done

        cd "$CARGO_MANIFEST_DIR"
        if ! "$buildScriptBinary/bin/build-script-build" > "$out/output"; then
          cat "$out/output"
          exit 1
        fi

        # Cargo fails the build after a script reports an error, and shows
        # its warnings.
        failed=
        while IFS= read -r line; do
          case "$line" in
            cargo::error=* | cargo:error=*)
              echo "build script error: ''${line#*error=}" >&2
              failed=1
              ;;
            cargo::warning=* | cargo:warning=*) echo "build script warning: ''${line#*warning=}" >&2 ;;
          esac
        done < "$out/output"

        if [[ -n $failed ]]; then
          exit 1
        fi

        runHook postBuild
      '';
    }
