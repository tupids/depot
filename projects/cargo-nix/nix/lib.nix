# Each module sees the finished library as `cargo-nix`, so the modules can use each other's
# functions.
{
  lib,
  # The generator crate's binaries by the system they run on. nix/build.nix builds them with
  # cargo-nix's own toolchain, whatever toolchain a workspace uses.
  tools,
}:
lib.fix (
  cargo-nix:
    lib.foldl' (library: module: library // import module {inherit lib cargo-nix;}) {
      toolsFor = pkgs: let
        inherit (pkgs.stdenv.hostPlatform) system;
      in
        tools.${system} or (throw "cargo-nix: its generator is not built for ${system}. It is for ${lib.concatStringsSep ", " (lib.attrNames tools)}.");
    } [
      ./toolchain
      ./workspaces.nix
      ./generating.nix
      ./sources.nix
    ]
)
