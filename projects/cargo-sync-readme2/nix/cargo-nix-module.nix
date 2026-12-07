# A cargo-nix module that adds `cargo.syncReadme` to a workspace, through cargo-nix's `methods`.
{
  # The cargo-sync-readme2 package by the system it runs on.
  packages,
}: {lib, ...}: {
  /**
  A flake check that fails, with a diff, when a member's README is not what
  cargo-sync-readme2 renders from the member's crate docs. The docs are
  rustdoc's JSON from `cargo.doc`, with the features in the member's
  `[package.metadata.sync-readme] features`. The workspace's Rust has to write
  the rustdoc JSON format cargo-sync-readme2 reads, and the check names both
  versions when they differ.

  `.sync` on the result is a program that writes the README instead. Run it in
  the member's folder.

  # Inputs

  `package`
  : The member. It can be left out in a workspace of one member.

  # Example

  ```nix
  cargo = cargo-nix.lib.fromCargoLock {
    imports = [ cargo-sync-readme2.lib.cargoNixModule ];
    src = ./.;
    cargoNix = ./Cargo.nix;
    toolchain.pkgs = pkgs;
  };

  checks.${system}.readme = cargo.syncReadme { package = "server"; };
  ```
  */
  methods.syncReadme = cargo: args: let
    members = lib.attrNames cargo.data.members;
    name =
      args.package or (
        if lib.length members == 1
        then lib.head members
        else throw "cargo-sync-readme2: syncReadme needs `package` in a workspace of several members: ${lib.concatStringsSep ", " members}."
      );
    key = cargo.data.members.${name} or (throw "cargo-sync-readme2: syncReadme was given `${name}`, which is no member. The members are ${lib.concatStringsSep ", " members}.");
    package = cargo.data.packages.${key};
    unknown = lib.attrNames (removeAttrs args ["package"]);

    # rustdoc names the JSON after the crate it documents: the lib, or else the package's binary.
    # Cargo.nix lists a proc-macro as a `lib` too.
    library = lib.findFirst (target: target.kind == "lib") null package.targets;
    crate = lib.replaceStrings ["-"] ["_"] (
      if library != null
      then library.name
      else package.name
    );
    directory = "${cargo.config.src}/${package.source.path}";
    rustdocJson = cargo.doc {
      package = name;
      noDeps = true;
      json = true;
      features = package.metadata.sync-readme.features or [];
    };

    inherit (cargo.platform.host) pkgs;
    inherit (pkgs.stdenv.hostPlatform) system;
    tool = "${packages.${system} or (throw "cargo-sync-readme2: it is not built for ${system}. It is for ${lib.concatStringsSep ", " (lib.attrNames packages)}.")}/bin/cargo-sync-readme2";
  in
    assert lib.assertMsg (unknown == []) "cargo-sync-readme2: syncReadme takes only `package`, and was given ${lib.concatStringsSep ", " unknown}.";
    assert lib.assertMsg (package ? readme) "cargo-sync-readme2: syncReadme needs a `readme` in ${name}'s Cargo.toml.";
      pkgs.runCommand "${name}-readme-is-current" {
        passthru.sync = pkgs.writeShellApplication {
          name = "${name}-sync-readme";
          text = ''
            exec ${tool} sync --cargo-toml Cargo.toml --rustdoc-json ${rustdocJson}/${crate}.json --readme-md ${lib.escapeShellArg package.readme}
          '';
        };
      } ''
        if ! ${tool} test \
          --cargo-toml ${directory}/Cargo.toml \
          --rustdoc-json ${rustdocJson}/${crate}.json \
          --readme-md ${directory}/${package.readme}; then
          echo "The README of ${name} is out of date. Write it with the check's .sync program, in the member's folder." >&2
          exit 1
        fi

        touch $out
      '';
}
