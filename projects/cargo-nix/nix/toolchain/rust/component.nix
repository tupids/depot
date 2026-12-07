# One component of a Rust release for one platform, unpacked from its
# tarball and patched to run from the store. It follows rust-overlay's
# lib/mk-component-set.nix, which is where the reasons below come from.
{lib}: {
  # The build machine's package set, which runs the components.
  pkgs,
  version,
  # The `rustc` component for the build machine, which the tools that link
  # to librustc_driver need.
  rustc,
}: name: platform: entry: let
  inherit (pkgs.stdenv) hostPlatform;

  # These link to librustc_driver or libLLVM, which are in rustc's lib.
  linksToRustc = lib.elem name [
    "clippy-preview"
    "clippy"
    "miri-preview"
    "rust-analyzer-preview"
    "rust-analyzer"
    "rustc-codegen-cranelift-preview"
    "rustc-dev"
    "rustfmt-preview"
    "rustfmt"
  ];
  # Only HTML, which there is no point in scanning.
  dontFixup = lib.elem name ["rust-docs" "rustc-docs"];
  patchesElf = !dontFixup && !hostPlatform.isDarwin;
  inherit (pkgs) path;
in
  pkgs.stdenvNoCC.mkDerivation {
    pname = name;
    inherit version dontFixup;
    name = "${name}-${version}-${platform}";
    src = pkgs.fetchurl {inherit (entry) url hash;};

    # Unpacking and patching is quicker than sending the tarball to a
    # builder and the result back.
    preferLocalBuild = true;

    nativeBuildInputs = [pkgs.gnutar] ++ lib.optional patchesElf pkgs.autoPatchelfHook;
    buildInputs =
      lib.optional (lib.elem name ["rustc" "cargo" "llvm-tools-preview" "llvm-tools"]) pkgs.zlib
      ++ lib.optional linksToRustc rustc;
    # Most binaries need libgcc_s, and nightly rustc libstdc++. Taken as
    # host-to-host so the compiler wrapper does not see them as the target's.
    depsHostHost = lib.optional patchesElf pkgs.gccForLibs.lib;

    dontConfigure = true;
    dontBuild = true;
    dontStrip = true;

    # The tarball is rust-installer's format: directories of files, each
    # listed in its manifest.in.
    installPhase = ''
      runHook preInstall
      mkdir -p $out
      while read -r part; do
        cut -d: -f2 <"$part/manifest.in" | tar -cf - -C "$part" --files-from - | tar -xC $out
      done <./components
      rm -rf $out/etc/bash_completion.d
      rmdir --ignore-fail-on-non-empty $out/etc 2>/dev/null || true
      runHook postInstall
    '';

    postFixup =
      # Darwin's binaries find rustc's libraries by a relative path, which
      # is kept working by linking them in.
      lib.optionalString (hostPlatform.isDarwin && linksToRustc) ''
        if [[ -d $out/lib ]]; then
          ${pkgs.lndir}/bin/lndir -silent ${rustc}/lib $out/lib
        else
          ln -sT ${rustc}/lib $out/lib
        fi
      ''
      # rustc links some targets with its own lld through `gcc-ld/ld.lld`,
      # which x86_64 Linux does by default. It gets nixpkgs' linker wrapper
      # so it is given the dynamic linker and library paths as `ld` is.
      + lib.optionalString (name == "rustc") ''
        wrap() {
          export prog="$3"
          export use_response_file_by_default=0
          substituteAll "$2" "$1"
          chmod +x "$1"
        }

        linkers=( $out/lib/rustlib/*/bin/gcc-ld/ld.lld )
        if [[ -e ''${linkers[0]} ]]; then
          mkdir -p $out/nix-support
          substituteAll ${path + "/pkgs/build-support/wrapper-common/utils.bash"} $out/nix-support/utils.bash
          substituteAll ${path + "/pkgs/build-support/bintools-wrapper/add-flags.sh"} $out/nix-support/add-flags.sh
          substituteAll ${path + "/pkgs/build-support/bintools-wrapper/add-hardening.sh"} $out/nix-support/add-hardening.sh
          ${lib.optionalString (builtins.pathExists (path + "/pkgs/build-support/wrapper-common/darwin-sdk-setup.bash")) ''
          substituteAll ${path + "/pkgs/build-support/wrapper-common/darwin-sdk-setup.bash"} $out/nix-support/darwin-sdk-setup.bash
        ''}
          for linker in "''${linkers[@]}"; do
            unwrapped="$(dirname "$linker")-unwrapped/ld.lld"
            mkdir -p "$(dirname "$unwrapped")"
            mv "$linker" "$unwrapped"
            wrap "$linker" ${path + "/pkgs/build-support/bintools-wrapper/ld-wrapper.sh"} "$unwrapped"
          done
        fi
      '';

    # What the linker wrapper's scripts read.
    env = lib.optionalAttrs (name == "rustc") {
      inherit (pkgs.stdenv.cc.bintools) expandResponseParams shell suffixSalt wrapperName coreutils_bin;
      hardening_unsupported_flags = "";
    };

    passthru = {inherit platform;};
  }
