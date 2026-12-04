{
  workspace.josh = true;
  workspace.direnv = true;

  module = {inputs, ...}: {
    perSystem = {pkgs, ...}: let
      # default.nix predates the workspace. It only reads the pins of chatterino's submodules.
      outputs = import ./default.nix {
        npins = inputs;
        inherit pkgs;
      };
    in {
      inherit (outputs) packages;
      devShells.default = import ./shell.nix {
        inherit pkgs;
        project = outputs.packages.default;
      };
      buildJobs = outputs.packages;
    };
  };
}
