{ inputs, mkGitHooks, ... }:
let
  hooks = {
    statix.enable = true;
    nixfmt.enable = true;
    flake-checker.enable = true;
    deadnix.enable = true;
  };
in
{
  imports = [
    inputs.pre-commit-hooks.flakeModule
  ];
  perSystem =
    { pkgs, ... }:
    {
      pre-commit = {
        check.enable = true;
        settings = {
          inherit hooks;
        };
      };
      # The same hooks before a commit, for whoever turned them on with `tupids hooks`.
      gitHooks = mkGitHooks { inherit pkgs hooks; };
    };
}
