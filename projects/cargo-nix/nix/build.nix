{
  pkgs,
  rust-overlay,
}: rec {
  # rust-overlay's toolchains are the upstream builds, which compile much faster than nixpkgs'
  # rustc. The overlay is laid over `pkgs` alone, since `pkgs.extend` would evaluate a second
  # nixpkgs.
  rust = (pkgs.lib.fix (final: import rust-overlay (pkgs // final) pkgs)).rust-bin.fromRustupToolchainFile ../rust-toolchain.toml;

  # `tool` and `lib` refer to each other. The library builds the generator crate and runs its
  # binaries, and building the crate itself never runs them.
  tool = import ../cargo-nix {
    cargo-nix = lib;
    toolchain = {
      inherit pkgs;
      rustc = rust;
    };
  };

  lib = import ./lib.nix {
    inherit (pkgs) lib;
    tools.${pkgs.stdenv.hostPlatform.system} = tool.package.bins;
  };

  packages = {
    default = tool.package;

    # The generator runs cargo, and hashes each git repository from cargo's checkout with git, tar
    # and nix-hash.
    generate = pkgs.writeShellApplication {
      name = "cargo-nix-generate";
      runtimeInputs = [
        tool.package.bins.cargo-nix
        pkgs.cargo
        pkgs.rustc
        pkgs.git
        pkgs.gnutar
        pkgs.nix
      ];
      text = ''exec cargo-nix "$@"'';
    };

    docs = import ../docs {
      inherit pkgs;
      cargo-nix = lib;
    };
  };
}
