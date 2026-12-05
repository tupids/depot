{
  workspace.josh = true;
  workspace.direnv = true;

  module =
    { self, ... }:
    {
      perSystem =
        {
          config,
          pkgs,
          workspaceShell,
          ...
        }:
        {
          packages.default = pkgs.callPackage ./dist/nix/package.nix { };
          buildJobs.default = config.packages.default;

          devShells.default = pkgs.mkShell {
            inputsFrom = [ workspaceShell ];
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
        };

      flake.nixosModules.default = import ./dist/nix/module.nix self;
    };
}
