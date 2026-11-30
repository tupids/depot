{
  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixpkgs-unstable";

    x1e-nixos-config = {
      url = "github:kuruczgy/x1e-nixos-config";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    home-manager = {
      url = "github:nix-community/home-manager";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    vscode-server = {
      url = "github:nix-community/nixos-vscode-server";
    };

    nix-index-database = {
      url = "github:nix-community/nix-index-database";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    technorino = {
      url = "git+https://github.com/2547techno/technorino?submodules=1";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    lanzaboote = {
      url = "github:nix-community/lanzaboote";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    # Night light for COSMIC until it has its own: a root helper writes the
    # colour curve to the display (briefly taking the screen, hence a flicker).
    cosmic-nightlight = {
      url = "github:cosmic-nightlight/cosmic-nightlight/v0.6.0";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    # Builds Cabin with one derivation per rustc invocation, so a change to
    # its code rebuilds only the crate (home/modules/cabin/package.nix).
    cargo-nix = {
      url = "github:troymoder/cargo-nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    determinate.url = "https://flakehub.com/f/DeterminateSystems/determinate/*";
  };

  outputs = {
    self,
    nixpkgs,
    x1e-nixos-config,
    home-manager,
    vscode-server,
    nix-index-database,
    technorino,
    lanzaboote,
    cosmic-nightlight,
    cargo-nix,
    determinate,
    ...
  }: let
    variables = import ./variables.nix;

    mkSystem = {
      buildName,
      system,
      extraModules ? [],
    }: let
      pkgs = import nixpkgs {
        inherit system;
        config.allowUnfree = true;
        overlays = [
          (final: prev: {
            cargoNixLib = cargo-nix.lib;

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
      nixpkgs.lib.nixosSystem {
        inherit system pkgs;
        specialArgs = {
          inherit buildName nixpkgs variables;
        };
        modules =
          [
            determinate.nixosModules.default
            ({pkgs, ...}: {
              services.envfs.enable = true;
              programs.nix-ld.enable = true;
            })
            home-manager.nixosModules.home-manager
            nix-index-database.nixosModules.default
            vscode-server.nixosModules.default
            lanzaboote.nixosModules.lanzaboote
            cosmic-nightlight.nixosModules.default
            {
              home-manager.useGlobalPkgs = true;
              home-manager.extraSpecialArgs = {
                inherit technorino variables;
              };
              home-manager.sharedModules = [
                nix-index-database.homeModules.default
                ./home/modules
              ];

              systemd.services."systemd-timedated".environment.SYSTEMD_ETC_LOCALTIME = "/etc/localtime";
            }
            ./system/modules
            ./system/${buildName}.nix
          ]
          ++ extraModules;
      };
  in {
    nixosConfigurations = {
      thinkpad = mkSystem {
        buildName = "thinkpad";
        system = "aarch64-linux";
        extraModules = [x1e-nixos-config.nixosModules.x1e];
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
      liveIso = nixpkgs.lib.nixosSystem {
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

    packages.x86_64-linux.iso = self.nixosConfigurations.liveIso.config.system.build.isoImage;
    formatter = nixpkgs.lib.genAttrs ["x86_64-linux" "aarch64-linux"] (s: nixpkgs.legacyPackages.${s}.alejandra);
  };
}
