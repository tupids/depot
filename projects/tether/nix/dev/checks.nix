{
  nixpkgs,
  home-manager,
  pkgs,
  tether,
  mkOutputs,
  consumer,
  ...
}: let
  inherit (pkgs) lib;
  inherit (tether.rust-workspace) host;

  # The page only builds for the browser, and its tests only run in one.
  members = {
    workspace = true;
    exclude = ["web"];
  };

  # crates/vcam/tests/shim.rs preloads libvcam.so from beside the test binary, where cargo leaves
  # it. The runner copies each test into a folder with the nix-built one.
  vcamRunner = pkgs.writeShellScript "vcam-test" ''
    folder=$(mktemp -d)
    cp "$1" "$folder/test"
    ln -s ${tether.components.vcam.packages.vcam}/lib/libvcam.so "$folder/"
    shift
    exec "$folder/test" "$@"
  '';
in {
  checks =
    {
      clippy = host.clippy (members // {allTargets = true;});

      cargo-nix = host.cargoNixCheck;

      tests = pkgs.linkFarmFromDrvs "tether-tests" (
        [
          (host.nextest (members
            // {
              exclude = members.exclude ++ ["vcam"];
              junit = true;
            }))
        ]
        # The shim is for Linux's V4L2 only.
        ++ lib.optional pkgs.stdenv.hostPlatform.isLinux (host.nextest {
          package = "vcam";
          junit = true;
          run.env."CARGO_TARGET_${pkgs.stdenv.hostPlatform.rust.cargoEnvVarTarget}_RUNNER" = "${vcamRunner}";
        })
      );

      dprint = tether.dprint.check;
    }
    // lib.concatMapAttrs (_: component: component.checks or {}) tether.components
    // {
      # tetherd as the modules and the overlay build it for a consumer whose nixpkgs config accepted
      # the Android SDK's licence. nixpkgs is imported again because the flake's own `pkgs` already
      # carries `tetherBuild`.
      consumer-accepted =
        (mkOutputs {
          pkgs = import nixpkgs {
            inherit (pkgs) config;
            system = pkgs.stdenv.hostPlatform.system;
          };
        }).packages.default;
    }
    # The test boots NixOS machines.
    // lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {
      modules = import ./test.nix {
        inherit pkgs;
        inherit home-manager;
        modules = {
          nixos = consumer.nixosModules.default;
          homeManager = consumer.homeModules.default;
        };
      };
    };
}
