{
  workspace.depends = [ "projects/awakened-poe-flake" ];
  direnv = true;

  # The flake-shaped inputs that the files of this folder expect, built from the pins.
  inputs =
    {
      pins,
      flakes,
      workspace,
      lib,
      ...
    }:
    let
      inherit (pins)
        home-manager
        nix-index-database
        zen-browser
        noctalia
        nvf
        mnw
        deploy-rs
        sops-nix
        nix-gaming
        nur
        git-hooks
        nixos-hardware
        flake-parts
        nix-topology
        copyparty
        stylix
        tinted-schemes
        ;

      perSystem = f: lib.mapAttrs (_: f) flakes.nixpkgs.legacyPackages;

      inputs = {
        home-manager.nixosModules.home-manager = "${home-manager}/nixos";
        home-manager.lib = import "${home-manager}/lib" { inherit lib; };
        nix-index-database.homeModules.nix-index = "${nix-index-database}/home-manager-module.nix";
        zen.packages = perSystem (pkgs: import zen-browser { inherit pkgs; });
        noctalia.homeModules.default = "${noctalia}/nix/home-module.nix";
        nvf = flakes.call nvf {
          inherit (flakes) nixpkgs;
          mnw = flakes.call mnw { };
        };
        sops-nix.nixosModules.sops = "${sops-nix}/modules/sops";
        nur = rec {
          overlays.default = _final: prev: {
            nur = import nur {
              nurpkgs = prev;
              pkgs = prev;
            };
          };
          modules.nixos.default.nixpkgs.overlays = [ overlays.default ];
        };
        pre-commit-hooks.flakeModule = "${git-hooks}/flake-module.nix";
        nixos-hardware.nixosModules.lenovo-thinkpad-t480 = "${nixos-hardware}/lenovo/thinkpad/t480";
        flake-parts = flakes.call flake-parts { nixpkgs-lib = flakes.nixpkgs; };
        nix-topology = {
          flakeModule = "${nix-topology}/flake-module.nix";
          nixosModules.default = "${nix-topology}/nixos/module.nix";
        };
        copyparty.nixosModules.default = "${copyparty}/contrib/nixos/modules/copyparty.nix";
        inherit (workspace) awakened-poe-flake;
        # The base16 schemes as a pin. Reading one out of nixpkgs' base16-schemes would build that
        # package during evaluation, and the depot turns import from derivation off.
        inherit tinted-schemes;
        # deploy-rs and stylix need the other inputs in their flake.lock, so the lock is read and only
        # its nixpkgs is replaced.
        deploy-rs = flakes.compat deploy-rs;
        stylix = flakes.compat stylix;
        # nix-gaming is called with the workspace's nixpkgs, and its own flake.lock is not read. The
        # lock would add another nixpkgs tree to every evaluation.
        nix-gaming = flakes.call nix-gaming {
          inherit (flakes) nixpkgs;
          inherit (inputs) flake-parts;
          git-hooks = inputs.pre-commit-hooks;
        };
      };
    in
    inputs;

  module =
    { lib, config, ... }:
    {
      imports = [
        ./hosts
        ./overlays
        ./modules
        ./pkgs
        ./home/profiles
      ];
      systems = [ "x86_64-linux" ];
      perSystem =
        {
          pkgs,
          workspaceShell,
          ...
        }:
        {
          devShells.default = pkgs.mkShell {
            name = "snowflake";
            inputsFrom = [ workspaceShell ];
            packages = with pkgs; [
              sops
              just
              ruff
              stylua
              nushell
              nh
            ];
          };
          # The monorepo's `nix fmt` runs this with no paths, where nixfmt would read stdin.
          formatter = pkgs.writeShellScriptBin "nixfmt" ''
            exec ${lib.getExe pkgs.nixfmt-tree} "''${@:-.}"
          '';
        };

      # Every host takes its x86_64-linux hostPlatform default from hosts/common/nix.nix.
      flake.buildJobs.x86_64-linux = lib.mapAttrs (
        _: host: host.config.system.build.toplevel
      ) config.flake.nixosConfigurations;
    };
}
