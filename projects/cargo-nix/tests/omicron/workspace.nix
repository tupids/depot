# Omicron, Oxide's control plane: a large workspace with many git
# dependencies and system libraries, pinned and fetched here. Its Cargo.nix
# is generated beside this file, and crates.nix gives its -sys crates what
# they need. It builds with the Rust release its rust-toolchain.toml names.
{
  pkgs,
  cargo-nix,
  rust-overlay,
}: let
  src = import ./source.nix;
  overlaid = pkgs.lib.fix (final: import rust-overlay (pkgs // final) pkgs);
in
  cargo-nix.fromCargoLock {
    inherit src;
    cargoNix = ./Cargo.nix;
    toolchain = {
      inherit pkgs;
      rustc = overlaid.rust-bin.fromRustupToolchainFile "${src}/rust-toolchain.toml";
    };
    crates = import ./crates.nix src;
  }
