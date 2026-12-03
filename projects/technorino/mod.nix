{
  location = "projects/technorino";
  workspace = {};

  outputs = {
    npins,
    eachSystem,
    ...
  }:
    eachSystem ({pkgs, ...}: let 
      outputs = import ./default.nix {inherit npins pkgs;};
    in {
      inherit (outputs) packages;
      devShells.default = import ./shell.nix {inherit pkgs;};
      buildJobs = outputs.packages;
    });
}
