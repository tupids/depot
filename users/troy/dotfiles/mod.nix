{
  workspace.depends = ["projects/cargo-nix" "projects/technorino"];
  direnv = true;

  module = {
    inputs,
    workspace,
    flakes,
    withSystem,
    mkDprint,
    mkGitHooks,
    src,
    ...
  }: let
    inherit
      (inputs)
      nixpkgs
      x1e-nixos-config
      home-manager
      nixos-vscode-server
      nix-index-database
      lanzaboote
      cosmic-nightlight
      determinate
      nix-darwin
      deploy-rs
      helium-browser
      sops-nix
      ;

    nixosSystem = args:
      import "${nixpkgs}/nixos/lib/eval-config.nix" (args
        // {
          # lib.nixosSystem from nixpkgs' flake sets these. flake.source makes <nixpkgs> read the
          # nixpkgs registry entry, which `nix-shell -p` and home/modules/cabin/build-dev.sh use.
          # npins has no commit date, so the version suffix is the short revision alone.
          modules =
            args.modules
            ++ [
              {
                nixpkgs.flake.source = nixpkgs.outPath;
                # flake.source sets this entry with mkDefault. Determinate's module sets it to
                # FlakeHub's nixpkgs-weekly at a higher priority, so it is set here again.
                nix.registry.nixpkgs.to = {
                  type = "path";
                  path = nixpkgs.outPath;
                };
                system.nixos.revision = nixpkgs.rev;
                system.nixos.versionSuffix = ".${nixpkgs.shortRev}";
              }
            ];
        });

    variables = import ./variables.nix;

    mkSystem = {
      buildName,
      system,
      extraModules ? [],
    }: let
      # lanzaboote and cosmic-nightlight build with nixpkgs as it comes, without the overlay below
      # or unfree packages.
      plain = withSystem system ({pkgs, ...}: pkgs);
      pkgs = import nixpkgs {
        inherit system;
        config.allowUnfree = true;
        overlays = [
          (final: prev: {
            inherit (workspace) cargo-nix;

            # discord-phoenix from the pull request that adds it to nixpkgs
            # (https://github.com/NixOS/nixpkgs/pull/600743). pkgs/discord-phoenix is a copy of its
            # folder at commit 11b9cf58693b, because a pin of that branch downloads all of nixpkgs
            # on every evaluation. Once the nixpkgs pin has it, this is
            # prev.discord-phoenix.override and the folder goes.
            #
            # Without the FHS environment, so that /run/opengl-driver/lib can be taken off the
            # runpaths. With it Discord's media engine finds libcuda and libnvidia-encode, probes
            # them on every start, which wakes the dGPU, and ranks NVENC above the iGPU's encoders.
            discord-phoenix = (final.callPackage ./pkgs/discord-phoenix/package.nix {useFHSEnv = false;}).overrideAttrs (old:
              {
                appendRunpaths = final.lib.remove "/run/opengl-driver/lib" old.appendRunpaths;
              }
              # Discord's x86-64 package ships no icon, so nixpkgs' entry has the generic
              # internet-chat one. The arm64 package has its own.
              // final.lib.optionalAttrs final.stdenv.hostPlatform.isx86_64 {
                postInstall = ''
                  entry=$out/share/applications/com.discord.libdiscord.desktop
                  sed 's/^Icon=.*/Icon=com.discord.libdiscord/' $entry > entry.desktop
                  rm $out/share/applications
                  install -Dm644 entry.desktop $entry
                  install -Dm644 ${final.papirus-icon-theme}/share/icons/Papirus/64x64/apps/discord.svg \
                    $out/share/icons/hicolor/scalable/apps/com.discord.libdiscord.svg
                '';
              });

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

            openpencil = final.callPackage ./pkgs/openpencil/package.nix {
              inherit (inputs) rust-overlay;
            };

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

            sbctl = prev.sbctl.overrideAttrs (_old: {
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
            (flakes.compat determinate).nixosModules.default
            {
              services.envfs.enable = true;
              programs.nix-ld.enable = true;
            }
            "${home-manager}/nixos"
            "${sops-nix}/modules/sops"
            "${nix-index-database}/nixos-module.nix"
            "${nixos-vscode-server}/modules/vscode-server"
            (import lanzaboote {
              inherit (inputs) rust-overlay;
              pkgs = plain;
            }).nixosModules.lanzaboote
            (import "${cosmic-nightlight}/nix/module.nix" {
              self.packages.${system}.default = plain.callPackage "${cosmic-nightlight}/nix/package.nix" {};
            })
            {
              home-manager.useGlobalPkgs = true;
              home-manager.extraSpecialArgs = {
                inherit variables;
                # The build CI caches, with nixpkgs as it comes.
                technorino.packages = workspace.technorino.packages.${system};
              };
              home-manager.sharedModules = [
                "${nix-index-database}/home-manager-module.nix"
                "${helium-browser}/modules/home-manager"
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
      server2 = mkSystem {
        buildName = "server2";
        system = "x86_64-linux";
      };
      server3 = mkSystem {
        buildName = "server3";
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

    # The rented Mac mini, an aarch64-darwin builder. system/modules/mac-builder.nix points the
    # laptops at it.
    macPkgs = import nixpkgs {
      system = "aarch64-darwin";
      overlays = [(flakes.compat deploy-rs).overlays.default];
    };

    mac = import "${nix-darwin}/eval-config.nix" {
      inherit (macPkgs) lib;
      specialArgs = {inherit variables;};
      modules = [
        (flakes.compat determinate).darwinModules.default
        {nixpkgs.pkgs = macPkgs;}
        ./system/mac.nix
      ];
    };

    # deploy-rs' activation script for a NixOS system, built for the server.
    serverPkgs = import nixpkgs {
      system = "x86_64-linux";
      overlays = [(flakes.compat deploy-rs).overlays.default];
    };
  in {
    flake = {
      inherit nixosConfigurations;
      darwinConfigurations = {inherit mac;};

      # Builds on the Mac itself. The Mac is reached through the rental's gateway port, and
      # system/mac.nix gives rentamac sudo without a password. The first deploy, before that rule
      # exists, needs `--interactive-sudo true`.
      deploy.nodes.mac = {
        hostname = "gate1.rentamac.io";
        sshUser = "rentamac";
        sshOpts = ["-p" "22427"];
        user = "root";
        # /tmp is a symlink on macOS, and the activation never saw the confirmation in it, so
        # magic rollback undid a good deploy.
        tempPath = "/private/tmp";
        remoteBuild = true;
        profiles.system.path = macPkgs.deploy-rs.lib.activate.darwin mac;
      };

      # Builds on the server itself, which is reached by its tailnet name. system/server.nix gives
      # the user sudo without a password. The first deploy, before that rule exists, needs
      # `--interactive-sudo true`. A deploy that cuts the connection is rolled back by deploy-rs'
      # magic rollback, which matters on a machine with no console at hand.
      deploy.nodes.server = {
        hostname = "troy-server";
        sshUser = variables.username;
        user = "root";
        remoteBuild = true;
        profiles.system.path = serverPkgs.deploy-rs.lib.activate.nixos nixosConfigurations.server;
      };
      deploy.nodes.server2 = {
        hostname = "troy-server2";
        sshUser = variables.username;
        user = "root";
        remoteBuild = true;
        profiles.system.path = serverPkgs.deploy-rs.lib.activate.nixos nixosConfigurations.server2;
      };
      deploy.nodes.server3 = {
        hostname = "troy-server3";
        sshUser = variables.username;
        user = "root";
        remoteBuild = true;
        profiles.system.path = serverPkgs.deploy-rs.lib.activate.nixos nixosConfigurations.server3;
      };

      packages.x86_64-linux.iso = nixosConfigurations.liveIso.config.system.build.isoImage;
      buildJobs.x86_64-linux.framework = nixosConfigurations.framework.config.system.build.toplevel;
    };

    perSystem = {
      pkgs,
      workspaceShell,
      ...
    }: {
      packages.openpencil = pkgs.callPackage ./pkgs/openpencil/package.nix {
        inherit (inputs) rust-overlay;
      };

      devShells.default = pkgs.mkShell {
        inputsFrom = [workspaceShell];
        packages = [pkgs.deploy-rs pkgs.just];
      };

      gitHooks = mkGitHooks {
        inherit pkgs src;
        hooks = {
          # statix.toml holds its settings.
          statix.enable = true;
          deadnix = {
            enable = true;
            # cargo-nix writes these files.
            excludes = ["Cargo\\.nix$"];
          };
          # nil reports unused bindings that deadnix misses, such as one whose name an
          # `inherit (x) name;` repeats.
          nil = {
            enable = true;
            settings.denyWarnings = true;
            excludes = ["Cargo\\.nix$"];
          };
        };
      };

      # dprint.jsonc holds the settings and the files left alone.
      formatter = mkDprint {
        inherit pkgs;
        plugins = [inputs.dprint-plugin-alejandra];
      };
    };
  };
}
