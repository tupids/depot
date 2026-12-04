{
  workspace.josh = true;
  workspace.direnv = true;

  inputs =
    { pins, flakes, ... }:
    {
      pre-commit-hooks.flakeModule = "${pins.git-hooks}/flake-module.nix";
      flake-parts = flakes.call pins.flake-parts { nixpkgs-lib = flakes.nixpkgs; };
    };

  module = {
    systems = [ "x86_64-linux" ];
    imports = [
      ./pkgs
      ./modules
    ];
    perSystem =
      {
        pkgs,
        ...
      }:
      {
        devShells.default = pkgs.mkShell {
          name = "flake";
          packages = with pkgs; [
            statix
            just
            gh-markdown-preview
          ];
        };
        formatter = pkgs.writeShellScriptBin "nixfmt" ''
          exec ${pkgs.lib.getExe pkgs.nixfmt-tree} "''${@:-.}"
        '';
      };
  };
}
