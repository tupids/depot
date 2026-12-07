{
  pkgs,
  rust-overlay,
  advisory-db,
}: rec {
  # The official builds compile much faster than nixpkgs' rustc. The dev shell gets every
  # component rust-toolchain.toml lists.
  rust =
    (lib.rustToolchain {
      inherit pkgs;
      toolchain = ../rust-toolchain.toml;
    }).full;

  # `tool` and `lib` refer to each other. The library builds the generator crate and runs its
  # binaries, and building the crate itself never runs them.
  tool = import ../cargo-nix {
    cargo-nix = lib;
    toolchain = {
      inherit pkgs;
      rustToolchain = ../rust-toolchain.toml;
    };
  };

  lib = import ./lib.nix {
    inherit (pkgs) lib;
    tools.${pkgs.stdenv.hostPlatform.system} = tool.package.bins;
    manifests = "${rust-overlay}/manifests";
    advisoryDb = advisory-db;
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
