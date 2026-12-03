{
  location = "users/troy/troymoder.dev";
  workspace = {};

  outputs = {eachSystem, ...}:
    eachSystem ({
      pkgs,
      workspaceShell,
      ...
    }: {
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
    });
}
