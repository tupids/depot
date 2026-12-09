# The flake-parts module every mod.nix is evaluated with.
{
  systems,
  shells,
  perSystemOutputs,
}: {
  lib,
  flake-parts-lib,
  workspace,
  ...
}: let
  inherit (lib) mkOption types;
  inherit (flake-parts-lib) mkTransposedPerSystemModule mkPerSystemOption;

  # A program and the check of what it looks after. A single package is the program alone.
  programWithCheck = descriptions:
    types.nullOr (types.coercedTo types.package (program: {inherit program;}) (types.submodule {
      options = {
        program = mkOption {
          type = types.package;
          description = descriptions.program;
        };

        check = mkOption {
          type = types.nullOr types.package;
          default = null;
          description = descriptions.check;
        };
      };
    }));
in {
  imports = [
    (mkTransposedPerSystemModule {
      name = "buildJobs";
      option = mkOption {
        type = types.lazyAttrsOf types.package;
        default = {};
        description = "Derivations that CI builds and caches.";
      };
      file = ./module.nix;
    })
    # flake-parts' own `formatter` is one package, and .workspace/default.nix does not load it.
    (mkTransposedPerSystemModule {
      name = "formatter";
      option = mkOption {
        type = types.nullOr types.package;
        default = null;
        description = "Formats the module's files, run in the module's folder. It becomes the module's `fmt` app. `mkDprint` returns one.";
      };
      file = ./module.nix;
    })
    (mkTransposedPerSystemModule {
      name = "gitHooks";
      option = mkOption {
        type = programWithCheck {
          program = "What `tupids hooks` has git run before a commit, in the module's folder and with the staged files below it as arguments. The commit is refused when it fails.";
          check = "Fails when the hooks fail on a file of the module.";
        };
        default = null;
        description = "The module's hooks for a commit. A check becomes its `git-hooks` check. `mkGitHooks` returns one.";
      };
      file = ./module.nix;
    })
  ];

  # A mod.nix in flake-parts' `imports` would define these, since the module system reads its
  # fields as config. .workspace/default.nix fails when one is defined.
  options =
    lib.genAttrs ["workspace" "direnv" "members" "inputs" "module" "brawl"] (_:
      mkOption {
        type = types.raw;
        internal = true;
      })
    // {
      perSystem = mkPerSystemOption ({system, ...}: {
        _file = ./module.nix;

        _module.args = {
          workspaceShell = shells.${system};
          workspace' = lib.mapAttrs (_:
            lib.mapAttrs (output: value:
              if lib.elem output perSystemOutputs
              then value.${system} or {}
              else value))
          workspace;
        };
      });
    };

  config.systems = lib.mkDefault systems;
}
