{
  description = "A web page for working with mobile devices during development";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
  inputs.flake-parts = {
    url = "github:hercules-ci/flake-parts";
    inputs.nixpkgs-lib.follows = "nixpkgs";
  };
  inputs.rust-overlay = {
    url = "github:oxalica/rust-overlay";
    inputs.nixpkgs.follows = "nixpkgs";
  };
  inputs.cargo-nix = {
    url = "github:troymoder/cargo-nix";
    inputs.nixpkgs.follows = "nixpkgs";
    inputs.rust-overlay.follows = "rust-overlay";
  };
  inputs.process-compose-flake.url = "github:Platonic-Systems/process-compose-flake";
  # Only the home-manager module's test uses it (nix/lib/test.nix).
  inputs.home-manager = {
    url = "github:nix-community/home-manager";
    inputs.nixpkgs.follows = "nixpkgs";
  };

  # Every component has a package.nix next to its source, and nix/lib holds
  # what they share. Each file in nix/flake is a flake-parts module that gives
  # the outputs of one kind.
  outputs = inputs:
    inputs.flake-parts.lib.mkFlake {inherit inputs;} {
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "aarch64-darwin"
      ];

      imports = [
        ./nix/flake/packages.nix
        ./nix/flake/checks.nix
        ./nix/flake/dev.nix
        ./nix/flake/modules.nix
      ];
    };
}
