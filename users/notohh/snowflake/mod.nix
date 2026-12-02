{
  location = "users/notohh/snowflake";
  workspace = { };

  outputs =
    {
      lib,
      pkgsFor,
      flakes,
      eachSystem,
      flake-compat,
      home-manager,
      nix-index-database,
      zen-browser,
      noctalia,
      nvf,
      mnw,
      hyprland,
      deploy-rs,
      sops-nix,
      nix-gaming,
      nur,
      yazi,
      git-hooks,
      nixos-hardware,
      flake-parts,
      prismlauncher,
      nix-topology,
      copyparty,
      stylix,
      awakened-poe-flake,
      awww,
      chaotic,
      rust-overlay,
      ...
    }:
    let
      perSystem = f: lib.mapAttrs (_: f) pkgsFor;

      inputs = {
        inherit self;
        inherit (flakes) nixpkgs;
        home-manager.nixosModules.home-manager = "${home-manager}/nixos";
        nix-index-database.homeModules.nix-index = "${nix-index-database}/home-manager-module.nix";
        zen.packages = perSystem (pkgs: import zen-browser { inherit pkgs; });
        noctalia.homeModules.default = { pkgs, ... }: (import noctalia { inherit pkgs; }).homeModule;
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
        yazi.packages = perSystem (
          pkgs:
          let
            rust = (lib.fix (final: import rust-overlay (pkgs // final) pkgs)).rust-bin.stable.latest.default;
          in
          {
            default = pkgs.callPackage "${yazi}/nix/yazi.nix" {
              yazi-unwrapped = pkgs.callPackage "${yazi}/nix/yazi-unwrapped.nix" {
                version = (lib.importTOML "${yazi}/Cargo.toml").workspace.package.version;
                rev = builtins.substring 0 7 yazi.revision;
                rustPlatform = pkgs.makeRustPlatform {
                  cargo = rust;
                  rustc = rust;
                };
              };
            };
          }
        );
        pre-commit-hooks.flakeModule = "${git-hooks}/flake-module.nix";
        nixos-hardware.nixosModules.lenovo-thinkpad-t480 = "${nixos-hardware}/lenovo/thinkpad/t480";
        flake-parts = flakes.call flake-parts { nixpkgs-lib = flakes.nixpkgs; };
        nix-topology = {
          flakeModule = "${nix-topology}/flake-module.nix";
          nixosModules.default = "${nix-topology}/nixos/module.nix";
        };
        copyparty = {
          nixosModules.default = "${copyparty}/contrib/nixos/modules/copyparty.nix";
          overlays.default =
            final: prev:
            import "${copyparty}/contrib/package/nix/overlay.nix" final prev
            // {
              copypartyFlake = flakes.sourceInfo copyparty;
            };
        };
        awakened-poe-flake.packages = perSystem (pkgs: {
          awakened-poe-trade = pkgs.callPackage "${awakened-poe-flake}/pkgs/awakened-poe-trade.nix" {
            # The PoE CDN changed TransferOrb.png after awakened-poe-flake (6a63e06) pinned its hash.
            fetchurl =
              args:
              pkgs.fetchurl (
                args
                // lib.optionalAttrs (lib.hasSuffix "/TransferOrb.png" args.url) {
                  sha256 = "sha256-AUiqB48PL1gBmgu96gukx7JBENTOvvrxGer85xjXWiE=";
                }
              );
          };
          exiled-exchange-2 = pkgs.callPackage "${awakened-poe-flake}/pkgs/exiled-exchange-2.nix" { };
        });
        # These upstream default.nix files call flake-compat themselves, with their own flake.lock.
        deploy-rs = import deploy-rs;
        nix-gaming = import nix-gaming;
        prismlauncher = import prismlauncher;
        stylix = import stylix;
        awww = import awww;
        # Chaotic and Hyprland have no default.nix. Chaotic's modules read its own locked flakes, and
        # Hyprland builds from a dozen hyprwm flakes in its flake.lock.
        chaotic = (import flake-compat { src = chaotic; }).defaultNix;
        hyprland = (import flake-compat { src = hyprland; }).defaultNix;
      };

      shells = (eachSystem ({ workspaceShell, ... }: { shell = workspaceShell; })).shell;

      self =
        inputs.flake-parts.lib.mkFlake { inherit inputs; } {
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
              system,
              ...
            }:
            {
              devShells.default = pkgs.mkShell {
                name = "snowflake";
                inputsFrom = [ shells.${system} ];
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
