{
  location = "projects/awakened-poe-flake";
  workspace = { };
  outputs =
    {
      flakes,
      flake-parts,
      git-hooks,
      ...
    }:
    let
      inputs = {
        inherit self;
        inherit (flakes) nixpkgs;
        pre-commit-hooks.flakeModule = "${git-hooks}/flake-module.nix";
        flake-parts = flakes.call flake-parts { nixpkgs-lib = flakes.nixpkgs; };
      };

      self =
        inputs.flake-parts.lib.mkFlake { inherit inputs; } {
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
        }
        // {
          outPath = ./.;
          inherit inputs;
        };

    in
    removeAttrs self [
      "outPath"
      "inputs"
    ];
}
