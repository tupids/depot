# Each sub-module is one independent OpenTofu deployment, deployed through
# .github/workflows/deploy.yml and its approvals, except bootstrap, which an admin applies.
{
  location = "infrastructure";
  workspace = {};
  include = [./billing ./bootstrap ./runs-on];

  outputs = {
    mkDprint,
    dprint-plugin-alejandra,
    dprint-plugin-shfmt,
    eachSystem,
    ...
  }:
    eachSystem ({pkgs, ...}: let
      dprint = mkDprint {
        inherit pkgs;
        src = ./.;
        plugins = with pkgs.dprint-plugins; [
          dprint-plugin-alejandra
          dprint-plugin-shfmt
          dprint-plugin-markdown
          dprint-plugin-biome
          g-plane-pretty_yaml
        ];
      };
    in {
      formatter = dprint.fmt;
      checks.dprint = dprint.check;
      packages = import ./bootstrap {inherit pkgs;};
    });
}
