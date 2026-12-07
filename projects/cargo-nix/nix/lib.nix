# Each module sees the finished library as `cargo-nix`, so the modules can use each other's
# functions.
{
  lib,
  # The generator crate's binaries by the system they run on. nix/build.nix builds them with
  # cargo-nix's own toolchain, whatever toolchain a workspace uses.
  tools,
  # rust-overlay's `manifests` directory, which lists the official Rust builds for `rustToolchain`.
  manifests ? null,
  # rustsec's advisory-db, which `deny` checks Cargo.lock against.
  advisoryDb ? null,
}:
lib.fix (
  cargo-nix:
    lib.foldl' (library: module: library // import module {inherit lib cargo-nix;}) {
      toolsFor = pkgs: let
        inherit (pkgs.stdenv.hostPlatform) system;
      in
        tools.${system} or (throw "cargo-nix: its generator is not built for ${system}. It is for ${lib.concatStringsSep ", " (lib.attrNames tools)}.");
      rustManifests =
        if manifests != null
        then manifests
        else throw "cargo-nix: this copy of the library was made without rust-overlay's manifests, so it has no `rustToolchain`.";
      advisoryDb =
        if advisoryDb != null
        then advisoryDb
        else throw "cargo-nix: this copy of the library was made without rustsec's advisory-db, so `deny` cannot check advisories.";
    } [
      ./toolchain
      ./workspaces.nix
      ./generating.nix
      ./sources.nix
    ]
)
