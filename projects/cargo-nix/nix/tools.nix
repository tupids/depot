# The generator crate's binaries, built with the compiler of a toolchain. Each
# is its own derivation, so a step builds only the binary it runs.
{cargo-nix}: toolchain: let
  inherit (toolchain.host) host;
in
  (import ../cargo-nix {
    # Only the compiler, so the workspace's flags and settings do not reach
    # the generator.
    toolchain = {
      inherit (host) pkgs rustc clippy;
    };
    inherit cargo-nix;
  }).package.bins
