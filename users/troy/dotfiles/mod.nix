{
  location = "users/troy/dotfiles";
  workspace.imports = ["projects/cargo-nix" "projects/technorino"];

  outputs = {
    npins,
    workspace,
    lib,
    pkgsFor,
    nixpkgs,
    x1e-nixos-config,
    home-manager,
    nixos-vscode-server,
    nix-index-database,
    lanzaboote,
    cosmic-nightlight,
    determinate,
    flake-compat,
    ...
  }: let
    nixosSystem = args:
      import "${nixpkgs}/nixos/lib/eval-config.nix" (args
        // {
          # lib.nixosSystem from nixpkgs' flake sets these. flake.source pins <nixpkgs> and the
          # nixpkgs registry entry to this nixpkgs (home/modules/cabin/build-dev.sh uses <nixpkgs>).
          # npins has no commit date, so the version suffix is the short revision alone.
          modules =
            args.modules
            ++ [
              {
                nixpkgs.flake.source = nixpkgs.outPath;
                system.nixos.revision = nixpkgs.revision;
                system.nixos.versionSuffix = ".${builtins.substring 0 7 nixpkgs.revision}";
              }
            ];
        });

    variables = import ./variables.nix;

    mkSystem = {
      buildName,
      system,
      extraModules ? [],
    }: let
      # cargo-nix, lanzaboote and cosmic-nightlight build with nixpkgs as it comes, without the
      # overlay below or unfree packages.
      plain = pkgsFor.${system};
      pkgs = import nixpkgs {
        inherit system;
        config.allowUnfree = true;
        overlays = [
          (final: prev: {
            cargoNixLib = import workspace.cargo-nix {
              inherit npins;
              pkgs = plain;
            };

            # Keep a package but drop its .desktop files (CLI tools that ship launcher entries).
            noDesktopEntry = pkg:
              final.symlinkJoin {
                name = "${pkg.name}-no-desktop";
                paths = [pkg];
                postBuild = "rm -rf $out/share/applications";
              };

            # Super+Up on a free-floating window maximizes it, and pressed again
            # snaps it to the top half (upstream snaps first, then moves it on to
            # the workspace above). And a window that asks for blur behind it
            # (ext-background-effect) gets it with COSMIC's frosted windows off:
            # Cabin's file explorer is navy glass; libcosmic apps only ask when
            # frosted windows is on, so they don't change.
            cosmic-comp = prev.cosmic-comp.overrideAttrs (old: {
              patches =
                (old.patches or [])
                ++ [
                  ./patches/cosmic-comp-up-maximizes.patch
                  ./patches/cosmic-comp-window-blur.patch
                ];
              # The patches keep it off the binary cache, and the test pass compiles the crate a second time.
              doCheck = false;
              # Upstream's Cargo.toml sets lto = "fat" for release, and its link step dominates the local rebuild.
              env = (old.env or {}) // {CARGO_PROFILE_RELEASE_LTO = "thin";};
            });

            # cabind serves org.freedesktop.Notifications (popups and the date
            # menu's list). cosmic-notifications must keep running, as
            # cosmic-session restarts the panel whenever it exits, so it takes
            # a name nobody calls instead.
            cosmic-notifications = prev.cosmic-notifications.overrideAttrs (old: {
              patches = (old.patches or []) ++ [./patches/cosmic-notifications-unused-name.patch];
            });

            # SSH over QUIC; not in nixpkgs.
            quicssh-rs = final.rustPlatform.buildRustPackage {
              pname = "quicssh-rs";
              version = "0.1.5-unstable-2026-11-19";
              src = final.fetchFromGitHub {
                owner = "oowl";
                repo = "quicssh-rs";
                rev = "0823c97eda51d82d5df34e5fd6ca1083879378df";
                hash = "sha256-fUqlwAEgzE4mJaMvLoEtwn+wIYmcAV1/Av9rMmYX83w=";
              };
              cargoHash = "sha256-qN8QcKs/tITeCPb+3MsIhLRtYHqkACw2A0L/yHN/tY8=";
            };

            sbctl = prev.sbctl.overrideAttrs (old: {
              version = "0.19-unstable-2026-xx-xx";
              src = final.fetchFromGitHub {
                owner = "troykomodo";
                repo = "sbctl";
                rev = "16c0ce6cebd087b30496771fe8f828db78dc05b9";
                hash = "sha256-FugQYc1m4aJ86MCfbjwQ8smk0PkKrBTYw/oRLrB3LdA=";
              };
              vendorHash = "sha256-7BqYRPCItEvjCQ1oRuoP1BLXyZ2htXjctkMMCiskFHE=";
            });
          })
        ];
      };
    in
      nixosSystem {
        inherit system pkgs;
        specialArgs = {
          inherit buildName nixpkgs variables;
        };
        modules =
          [
            # Determinate's module builds Determinate Nix from the inputs in its own flake.lock.
            (import flake-compat {src = determinate;}).defaultNix.nixosModules.default
            {
              services.envfs.enable = true;
              programs.nix-ld.enable = true;
            }
            "${home-manager}/nixos"
            "${nix-index-database}/nixos-module.nix"
            "${nixos-vscode-server}/modules/vscode-server"
            (import lanzaboote {
              inherit (npins) rust-overlay;
              pkgs = plain;
            }).nixosModules.lanzaboote
            (import "${cosmic-nightlight}/nix/module.nix" {
              self.packages.${system}.default = plain.callPackage "${cosmic-nightlight}/nix/package.nix" {};
            })
            {
              home-manager.useGlobalPkgs = true;
              home-manager.extraSpecialArgs = {
                inherit variables;
                technorino = import workspace.technorino {inherit npins pkgs;};
              };
              home-manager.sharedModules = [
                "${nix-index-database}/home-manager-module.nix"
                ./home/modules
              ];

              systemd.services."systemd-timedated".environment.SYSTEMD_ETC_LOCALTIME = "/etc/localtime";
            }
            ./system/modules
            ./system/${buildName}.nix
          ]
          ++ extraModules;
      };

    nixosConfigurations = {
      thinkpad = mkSystem {
        buildName = "thinkpad";
        system = "aarch64-linux";
        extraModules = [(import x1e-nixos-config).nixosModules.x1e];
      };
      framework = mkSystem {
        buildName = "framework";
        system = "x86_64-linux";
      };
      server = mkSystem {
        buildName = "server";
        system = "x86_64-linux";
      };
      hetznerVpn = mkSystem {
        buildName = "hetznerVpn";
        system = "x86_64-linux";
      };
      liveIso = nixosSystem {
        system = "x86_64-linux";
        modules = [
          "${nixpkgs}/nixos/modules/installer/cd-dvd/installation-cd-graphical-gnome.nix"
          ({pkgs, ...}: {
            environment.systemPackages = with pkgs; [
              vim
              git
              htop
              cryptsetup
            ];
            services.openssh.enable = true;
            networking.hostName = "nixos-live";
          })
        ];
      };
    };
  in {
    inherit nixosConfigurations;

    packages.x86_64-linux.iso = nixosConfigurations.liveIso.config.system.build.isoImage;
    buildJobs.x86_64-linux.framework = nixosConfigurations.framework.config.system.build.toplevel;
    # The monorepo's `nix fmt` runs this with no paths, where alejandra would read stdin.
    # cargo-nix writes the Cargo.nix files, so they stay as it writes them.
    formatter = lib.mapAttrs (_: pkgs:
      pkgs.writeShellScriptBin "alejandra" ''
        exec ${pkgs.alejandra}/bin/alejandra --exclude ./home/modules/cabin/Cargo.nix -q --exclude ./system/modules/cabin-ec/Cargo.nix "''${@:-.}"
      '')
    pkgsFor;
  };
}
