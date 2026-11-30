# The checks of the whole workspace. A component's own are in its package.nix.
{
  inputs,
  self,
  packagesFor,
  ...
}: {
  perSystem = {
    pkgs,
    lib,
    tether,
    ...
  }: let
    inherit (tether.workspace) host;

    # The page only builds for the browser, and its tests only run in one.
    members = {
      workspace = true;
      exclude = ["web"];
    };

    # crates/vcam/tests/shim.rs preloads the shim from beside the test, where
    # cargo leaves it, so each of its tests runs from a copy next to one.
    vcamRunner = pkgs.writeShellScript "vcam-test" ''
      folder=$(mktemp -d)
      cp "$1" "$folder/test"
      ln -s ${host.build {package = "vcam";}}/lib/libvcam.so "$folder/"
      shift
      exec "$folder/test" "$@"
    '';
  in {
    checks =
      {
        # As `cargo clippy --all-targets`, with the workspace's lints.
        clippy = host.clippy (members // {allTargets = true;});

        # Cargo.nix has to match the manifests and Cargo.lock.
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

        dprint =
          pkgs.runCommand "tether-dprint"
          {
            nativeBuildInputs = [tether.dprint];
            src = ../../.;
          }
          ''
            cd $src
            DPRINT_CACHE_DIR=$TMPDIR dprint check
            mkdir -p $out
          '';
      }
      // lib.concatMapAttrs (_: component: component.checks or {}) tether.components
      // {
        # tetherd as the modules and the overlay build it, for someone whose
        # nixpkgs config accepted the Android SDK's licence. A fresh nixpkgs,
        # because the flake's own `pkgs` carries tether's build already.
        consumer-accepted =
          (packagesFor (import inputs.nixpkgs {
            inherit (pkgs) config;
            system = pkgs.stdenv.hostPlatform.system;
          })).default;
      }
      # The test boots NixOS machines.
      // lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {
        modules = import ../lib/test.nix {
          inherit pkgs;
          inherit (inputs) home-manager;
          modules = {
            nixos = self.nixosModules.default;
            homeManager = self.homeModules.default;
          };
        };
      };
  };
}
