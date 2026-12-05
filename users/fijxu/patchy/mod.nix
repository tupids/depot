{
  workspace.josh = true;
  workspace.direnv = true;

  module =
    {
      inputs,
      mkDprint,
      mkDprintHook,
      mkGitHooks,
      self,
      src,
      ...
    }:
    {
      perSystem =
        {
          config,
          lib,
          pkgs,
          workspaceShell,
          ...
        }:
        {
          packages.default = pkgs.callPackage ./dist/nix { };
          packages.container = pkgs.callPackage ./dist/docker { patchy = config.packages.default; };

          buildJobs = {
            inherit (config.packages) default container;
          };

          # The specs compile patchy themselves, so of the package's build only preBuild runs,
          # for the commit that src/patchy.cr reads.
          checks.spec = config.packages.default.overrideAttrs {
            name = "patchy-spec";
            inherit src;
            buildPhase = "runHook preBuild";
            doCheck = true;
            installPhase = "touch $out";
          };

          # dprint.json runs each of these on the files it formats.
          formatter = mkDprint {
            inherit pkgs;
            plugins = [
              {
                name = "dprint-plugin-exec";
                version = "0.9.0";
                zip = inputs."dprint-plugin-exec-${pkgs.stdenv.hostPlatform.system}";
              }
            ];
            path = with pkgs; [
              crystal_1_21
              biome
              prettier
              nixfmt
            ];
          };

          gitHooks = mkGitHooks {
            inherit pkgs src;
            hooks = {
              dprint = mkDprintHook config.formatter;
              ameba = {
                enable = true;
                name = "ameba";
                entry = lib.getExe pkgs.ameba;
                files = "\\.(cr|ecr)$";
                # ameba takes its files and exclusions from .ameba.yml.
                pass_filenames = false;
              };
            };
          };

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
              biome
              ameba
              # `dprint-fmt`, which `make fmt` runs
              config.formatter
              # for libmagic!
              file
              esbuild
            ];
          };
        };

      flake.nixosModules.default = import ./dist/nix/module.nix self;
    };
}
