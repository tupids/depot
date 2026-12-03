{
  location = "users/notohh/snowflake";
  workspace.imports = [ "projects/awakened-poe-flake" ];

  outputs =
    {
      lib,
      pkgsFor,
      flakes,
      eachSystem,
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
      awww,
      chaotic,
      rust-overlay,
      workspace,
      ...
    }:
    let
      perSystem = f: lib.mapAttrs (_: f) pkgsFor;

      inputs = {
        inherit self;
        inherit (flakes) nixpkgs;
        home-manager.nixosModules.home-manager = "${home-manager}/nixos";
        home-manager.lib = import "${home-manager}/lib" { inherit lib; };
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
        awakened-poe-flake.packages = perSystem (
          pkgs: import workspace.awakened-poe-flake { inherit pkgs; }
        );
        # deploy-rs and stylix need the other inputs in their flake.lock, so the lock is read and only
        # its nixpkgs is replaced.
        deploy-rs = flakes.compat deploy-rs;
        stylix = flakes.compat stylix;
        # awww, nix-gaming and PrismLauncher are built against the workspace's nixpkgs, and their own
        # flake.lock is not read. Each lock would add another nixpkgs tree to every evaluation.
        awww = flakes.call awww {
          inherit (flakes) nixpkgs;
          inherit rust-overlay;
        };
        nix-gaming = flakes.call nix-gaming {
          inherit (flakes) nixpkgs;
          inherit (inputs) flake-parts;
          git-hooks = inputs.pre-commit-hooks;
        };
        prismlauncher = flakes.call prismlauncher {
          inherit (flakes) nixpkgs;
          # PrismLauncher's flake.lock is the only record of the revision its nbt submodule needs.
          libnbtplusplus =
            let
              inherit ((lib.importJSON "${prismlauncher}/flake.lock").nodes.libnbtplusplus) locked;
            in
            fetchTarball {
              url = "https://github.com/${locked.owner}/${locked.repo}/archive/${locked.rev}.tar.gz";
              sha256 = locked.narHash;
            };
        };
        # Chaotic's modules read its own locked flakes, and Hyprland builds from a dozen hyprwm flakes
        # in its flake.lock.
        chaotic = flakes.compat chaotic;
        hyprland = flakes.compat hyprland;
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
    ]
    // {
      # Every host takes its x86_64-linux hostPlatform default from hosts/common/nix.nix.
      buildJobs.x86_64-linux = lib.mapAttrs (
        _: host: host.config.system.build.toplevel
      ) self.nixosConfigurations;
    };
}
