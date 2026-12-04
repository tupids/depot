{
  description = "Patchy Nix Flake";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-utils.url = "github:numtide/flake-utils";
  };

  outputs =
    {
      self,
      nixpkgs,
      flake-utils,
    }:
    let
      supportSystems = [
        "aarch64-darwin"
        "aarch64-linux"
        "x86_64-darwin"
        "x86_64-linux"
      ];
    in
    flake-utils.lib.eachSystem supportSystems (
      system:
      let
        pkgs = nixpkgs.legacyPackages.${system};
      in
      {
        packages = {
          default = pkgs.callPackage ./dist/nix/package.nix { };
        };

        devShells.default = pkgs.mkShell {
          packages = with pkgs; [
            crystal_1_21
            libllvm
            libffi
            pkg-config
            # for the database
            sqlite
            crystal2nix
            nix-prefetch-git
            nix
            nixfmt
            nixd
            # for development purposes
            # nodejs to run prettier or any other program
            # made in JS and Node
            nodejs
            markdownlint-cli2
            prettier
            # for libmagic!
            file
            esbuild
            # for pre-commit hooks
            pre-commit
            # to test workflows locally
            forgejo-runner
          ];
        };
      }
    )
    // {
      nixosModules.default = import ./dist/nix/module.nix self;
    };
}
