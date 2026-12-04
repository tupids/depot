# Each member is one independent OpenTofu deployment, which an admin applies from their checkout
# (README.md).
{
  workspace.josh = true;

  members = [./billing ./bootstrap ./runs-on];

  module = {
    inputs,
    mkDprint,
    mkDprintHook,
    mkGitHooks,
    src,
    ...
  }: {
    perSystem = {
      config,
      pkgs,
      ...
    }: {
      formatter = mkDprint {
        inherit pkgs;
        plugins = with pkgs.dprint-plugins; [
          inputs.dprint-plugin-alejandra
          inputs.dprint-plugin-shfmt
          dprint-plugin-markdown
          dprint-plugin-biome
          g-plane-pretty_yaml
        ];
      };

      gitHooks = mkGitHooks {
        inherit pkgs src;
        hooks = {
          dprint = mkDprintHook config.formatter;
          statix.enable = true;
          deadnix.enable = true;
          # nil reports unused bindings that deadnix misses, such as one whose name an
          # `inherit (x) name;` repeats.
          nil = {
            enable = true;
            settings.denyWarnings = true;
          };
        };
      };

      packages = import ./bootstrap {inherit pkgs;};
    };
  };
}
