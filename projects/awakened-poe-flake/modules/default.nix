{ inputs, ... }:
{
  imports = [
    inputs.pre-commit-hooks.flakeModule
  ];
  perSystem.pre-commit = {
    check.enable = true;
    settings = {
      hooks = {
        statix.enable = true;
        nixfmt.enable = true;
        flake-checker.enable = true;
        deadnix.enable = true;
      };
    };
  };
}
