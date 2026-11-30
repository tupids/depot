/**
Filtered sources: a workspace's manifests for `cargo metadata`, and one
crate's Rust files for building it.
*/
{lib, ...}: {
  /**
  The manifests and lockfile of a workspace, with empty stand-ins for the
  files cargo finds targets in. It is all the generator needs, so a
  `Cargo.nix` generated from it changes only when a manifest or the set of
  targets does. `cargoMetadata` applies it for you.

  # Inputs

  `pkgs`
  : Package set to build it with.

  `src`
  : The workspace, as a path or a filtered source. A store path is refused.

  # Example

  ```nix
  # Only the manifests and lockfile, with empty stand-ins for target files.
  manifests = cargo-nix.lib.cleanMetadataSource { inherit pkgs; src = ./.; };

  # What cargo would print for them, as a derivation holding JSON.
  metadata = cargo-nix.lib.cargoMetadata { inherit pkgs; src = manifests; };
  ```
  */
  cleanMetadataSource = {
    pkgs,
    src,
  }: let
    inherit (lib) fileset;

    root =
      if builtins.isPath (src.origSrc or src)
      then src.origSrc or src
      else throw "cargo-nix: cleanMetadataSource takes a path or a filtered source, not a store path";
    files = fileset.difference (fileset.fromSource src) (fileset.maybeMissing (root + "/target"));

    manifests = fileset.toList (
      fileset.intersection files (fileset.fileFilter (file: file.name == "Cargo.toml") root)
    );

    # The files cargo looks at to find a package's targets: its own
    # discovery places, and the paths the manifest names.
    targetFiles = manifest: let
      directory = dirOf manifest;
      toml = lib.importTOML manifest;
      build = toml.package.build or null;
      named =
        lib.concatMap (section: map (target: target.path or null) (lib.toList (toml.${section} or [])))
        [
          "lib"
          "bin"
          "test"
          "bench"
          "example"
        ];
      # A file directly in the directory, or a subdirectory's `main.rs`.
      discovered = relative:
        lib.optionals (builtins.pathExists (directory + "/${relative}")) (
          lib.mapAttrsToList
          (name: type:
            if type == "directory"
            then "${relative}/${name}/main.rs"
            else "${relative}/${name}")
          (
            lib.filterAttrs (name: type: type == "directory" || lib.hasSuffix ".rs" name) (
              builtins.readDir (directory + "/${relative}")
            )
          )
        );
    in
      map (relative: fileset.maybeMissing (directory + "/${relative}")) (
        [
          "build.rs"
          "src/lib.rs"
          "src/main.rs"
        ]
        ++ lib.optional (lib.isString build) build
        ++ lib.filter lib.isString named
        ++ lib.concatMap discovered [
          "src/bin"
          "tests"
          "benches"
          "examples"
        ]
      );
  in
    pkgs.runCommand "cargo-nix-manifests"
    {
      __structuredAttrs = true;
      manifests = fileset.toSource {
        inherit root;
        fileset = fileset.intersection files (
          fileset.fileFilter (file: file.name == "Cargo.toml" || file.name == "Cargo.lock") root
        );
      };
      sources = map (lib.path.removePrefix root) (
        fileset.toList (fileset.intersection files (fileset.unions (lib.concatMap targetFiles manifests)))
      );
    }
    ''
      cp -r "$manifests" "$out"
      chmod -R u+w "$out"
      for file in "''${sources[@]}"; do
        mkdir -p "$out/$(dirname "$file")"
        touch "$out/$file"
      done
    '';

  /**
  A directory filtered to `.rs` files, `Cargo.toml` and `Cargo.lock`,
  without `target/` or a subdirectory with a `Cargo.toml` of its own, which is
  another package. It is one crate's source, what a member is built from by
  default, so a file read with `include_str!` or by a build script is added
  to it with `lib.fileset.unions`, as below.

  # Inputs

  `src`
  : The directory, as a path.

  # Example

  ```nix
  # The server's Rust files and the templates it reads with include_str!.
  # The change reaches every call that builds the server, as a dependency
  # too.
  cargo = cargo-nix.lib.fromCargoLock {
    # …
    crates.server.src = lib.fileset.toSource {
      root = ./crates/server;
      fileset = lib.fileset.unions [
        (lib.fileset.fromSource (cargo-nix.lib.cleanRustSource ./crates/server))
        ./crates/server/templates
      ];
    };
  };
  ```
  */
  cleanRustSource = src:
    lib.cleanSourceWith {
      inherit src;
      name = "source";
      filter = import ./crate/rust-files.nix {inherit lib;};
    };
}
