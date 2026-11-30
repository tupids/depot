# The library, as the flake's `lib`. Each module sees the finished library as
# `cargo-nix`, so they can use each other's functions.
{lib}:
lib.fix (
  cargo-nix:
    lib.foldl' (library: module: library // import module {inherit lib cargo-nix;}) {} [
      ./toolchain
      ./workspaces.nix
      ./generating.nix
      ./sources.nix
    ]
)
