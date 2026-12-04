# The flake-parts module of a mod.nix that is one OpenTofu deployment: its commands as packages and
# its `validate` check. `name` is the module's location, and the deployment's state is kept under
# it.
name: spec: {inputs, ...}: {
  perSystem = {pkgs, ...}: let
    built = import ./default.nix ({
        inherit pkgs name;
        inherit (inputs) terranix;
      }
      // spec);
  in {
    packages = {
      inherit (built) plan apply destroy show output config;
      tofu = built.cli;
    };
    checks.validate = built.validate;
  };
}
