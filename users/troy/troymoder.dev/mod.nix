{
  workspace.josh = true;
  workspace.direnv = true;

  module = {
    mkGitHooks,
    src,
    ...
  }: {
    perSystem = {
      pkgs,
      workspaceShell,
      ...
    }: {
      gitHooks = mkGitHooks {
        inherit pkgs src;
        hooks = {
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

      # The monorepo's `nix fmt` runs this with no paths, where alejandra would read stdin.
      formatter = pkgs.writeShellScriptBin "alejandra" ''
        exec ${pkgs.alejandra}/bin/alejandra -q --exclude node_modules "''${@:-.}"
      '';

      devShells.default = pkgs.mkShell {
        name = "troymoder.dev-shell";
        inputsFrom = [workspaceShell];
        packages = with pkgs; [
          nodejs_22
          pnpm
          dprint
          jetbrains-mono
          typst
          just
          miniserve
          typos
          typstyle
        ];
        shellHook = ''
          export TYPST_FONT_PATHS="${pkgs.jetbrains-mono}/share/fonts"
        '';
      };
    };
  };
}
