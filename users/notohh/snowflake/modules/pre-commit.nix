{ inputs, ... }:
{
  imports = [
    inputs.pre-commit-hooks.flakeModule
  ];
  perSystem.pre-commit = {
    check.enable = true;
    settings = {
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
    };
  };
}
