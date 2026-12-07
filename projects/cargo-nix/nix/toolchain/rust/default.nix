# A Rust release from the official builds, as rust-overlay's manifests list
# them, cut into slices that hold only what one derivation uses. A slice of
# the same release and parts is the same derivation in every workspace, and
# adding a component to rust-toolchain.toml changes no slice that does not
# use it.
{lib}: let
  readManifest = import ./manifest.nix {inherit lib;};
  makeComponent = import ./component.nix {inherit lib;};
in
  {
    pkgs,
    # rust-overlay's `manifests` directory.
    manifests,
    # A rust-toolchain.toml, or its `[toolchain]` table as a set.
    toolchain,
  }: let
    described =
      if builtins.isAttrs toolchain
      then "the toolchain's `rustToolchain`"
      else toString toolchain;
    table =
      if builtins.isAttrs toolchain
      then toolchain
      else (lib.importTOML toolchain).toolchain or (throw "cargo-nix: ${described} has no [toolchain] table.");
    channel = table.channel or (throw "cargo-nix: ${described} names no `channel`.");
    manifest = readManifest manifests channel;
    inherit (manifest) version;

    host = pkgs.stdenv.hostPlatform.rust.rustcTarget;

    # The file's names without `-preview`, which older releases add.
    plain = lib.removeSuffix "-preview";
    profile = table.profile or "default";
    profileComponents =
      manifest.profiles.${profile} or (throw "cargo-nix: ${described} asks for the profile `${profile}`, which Rust ${version} does not have. It has ${lib.concatStringsSep ", " (lib.attrNames manifest.profiles)}.");
    allowed = map plain (profileComponents ++ table.components or []);
    allowedTargets = [host] ++ table.targets or [];

    # A component's name in the manifest, which can differ from the one
    # rust-toolchain.toml uses.
    nameInManifest = name:
      lib.findFirst (candidate: manifest.components ? ${candidate})
      (throw "cargo-nix: Rust ${version} has no `${name}` component.")
      [name "${name}-preview" (manifest.renames.${name} or name)];

    builtComponent = name: platform: let
      entries = manifest.components.${nameInManifest name};
    in
      makeComponent {
        inherit pkgs version;
        rustc = component "rustc" host;
      } (nameInManifest name)
      platform (
        entries.${platform} or entries."*" or (throw "cargo-nix: Rust ${version} has no `${name}` for ${platform}.")
      );

    # Every use of a component goes through here, so one the file does not
    # allow fails evaluation.
    component = name: platform:
      assert lib.assertMsg (lib.elem name allowed)
      "cargo-nix: this build needs the `${name}` component, and ${described} does not list it. Add it to `components`.";
      assert lib.assertMsg (name != "rust-std" || lib.elem platform allowedTargets)
      "cargo-nix: this build compiles for ${platform}, and ${described} does not list it. Add it to `targets`.";
        builtComponent name platform;

    # What a part of a slice adds: components, and programs in `bin` that
    # are wrapped to use the slice as their sysroot.
    parts = {
      rustdoc = {
        components = [];
        wrapped = {rustdoc = "${component "rustc" host}/bin/rustdoc";};
      };
      clippy = {
        components = [(component "clippy" host)];
        wrapped = {clippy-driver = "${component "clippy" host}/bin/clippy-driver";};
        # cargo-clippy runs the clippy-driver beside its own file, which has
        # to be the wrapped one.
        copied = ["${component "clippy" host}/bin/cargo-clippy"];
      };
      cargo.components = [(component "cargo" host)];
      rustfmt.components = [(component "rustfmt" host)];
      rust-analyzer.components = [(component "rust-analyzer" host)];
      rust-src.components = [(component "rust-src" "*")];
      llvm-tools.components = [(component "llvm-tools" host)];
    };

    # A toolchain with rustc and std for `targets`, and the parts in
    # `tools`. Its `bin/rustc` and the other compilers name the slice as
    # their sysroot, so they find only its std.
    slice = {
      targets ? [],
      tools ? [],
    }: let
      chosen = map (tool: parts.${tool} or (throw "cargo-nix: a toolchain slice has no part `${tool}`. It takes ${lib.concatStringsSep ", " (lib.attrNames parts)}.")) tools;
      rustc = component "rustc" host;
      components = [rustc] ++ map (component "rust-std") targets ++ lib.concatMap (part: part.components) chosen;
      wrapped = lib.foldl' (all: part: all // part.wrapped or {}) {rustc = "${rustc}/bin/rustc";} chosen;
      # The sysroot goes last, since cargo runs clippy-driver with rustc's
      # path as its first argument.
      wrapper = name: program: ''
        rm -f $out/bin/${name}
        cat > $out/bin/${name} <<EOF
        #!${pkgs.runtimeShell}
        for argument in "\$@"; do
          case "\$argument" in
            --sysroot | --sysroot=*) exec ${program} "\$@" ;;
          esac
        done
        exec ${program} "\$@" --sysroot $out
        EOF
        chmod +x $out/bin/${name}
      '';
    in
      pkgs.runCommand "rust-${version}${lib.concatMapStrings (part: "-${part}") (lib.unique (targets ++ tools))}" {
        passthru = {inherit version targets tools;};
      } ''
        mkdir -p $out/bin $out/lib/rustlib

        # Puts the entries of a directory into one of the slice's, linking
        # each entry, and going into a directory two components both have.
        merge() {
          local from=$1 into=$2 entry name kept
          for entry in "$from"/*; do
            name=$(basename "$entry")
            if [[ -L $into/$name && -d $into/$name && -d $entry ]]; then
              kept=$(readlink "$into/$name")
              rm "$into/$name"
              mkdir "$into/$name"
              merge "$kept" "$into/$name"
              merge "$entry" "$into/$name"
            elif [[ -d $into/$name && -d $entry ]]; then
              merge "$entry" "$into/$name"
            elif [[ ! -e $into/$name ]]; then
              ln -s "$entry" "$into/$name"
            fi
          done
        }

        for component in ${lib.concatStringsSep " " components}; do
          if [[ -d $component/lib/rustlib ]]; then
            merge $component/lib/rustlib $out/lib/rustlib
          fi
          if [[ -d $component/bin ]]; then
            for program in $component/bin/*; do
              ln -sf "$program" $out/bin/
            done
          fi
        done
        # rust-analyzer finds its proc-macro server under the sysroot.
        ln -s ${rustc}/libexec $out/libexec
        # rustdoc is in the rustc component, and only a slice with the part
        # has it.
        rm -f $out/bin/rustdoc
        ${lib.concatStrings (lib.mapAttrsToList wrapper wrapped)}
        ${lib.concatMapStrings (part:
          lib.concatMapStrings (program: ''
            rm -f $out/bin/$(basename ${program})
            cp ${program} $out/bin/
          '')
          part.copied or [])
        chosen}
      '';
  in {
    inherit version slice component;
    # The platforms the file lets builds compile for.
    targets = allowedTargets;

    # Everything the file lists, for a dev shell.
    full = slice {
      targets = allowedTargets;
      tools = ["rustdoc"] ++ lib.filter (tool: lib.elem tool allowed) ["clippy" "cargo" "rustfmt" "rust-analyzer" "rust-src" "llvm-tools"];
    };

    # rust-src's `library` directory, read from the component itself, since
    # pure evaluation does not follow a symlink from one store path into
    # another.
    rustSrc = "${component "rust-src" "*"}/lib/rustlib/src/rust/library";
    llvmTools = "${component "llvm-tools" host}/lib/rustlib/${host}/bin";
  }
