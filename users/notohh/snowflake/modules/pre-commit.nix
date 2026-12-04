{ inputs, mkGitHooks, ... }:
let
  hooks = {
    stylua.enable = true;
    statix.enable = true;
    nixfmt.enable = true;
    deadnix.enable = true;
    prettier = {
      enable = true;
      files = "\\.(js|ts|md|json)$";
      settings = {
        trailing-comma = "none";
      };
    };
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
