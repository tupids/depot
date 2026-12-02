# Every argument falls back to the pins in ./.nix/npins and the modules in ./.workspace, which this
# folder has when it is checked out on its own.
{
  npins ? import ./.nix/npins,
  system ? builtins.currentSystem,
  # Building tetherd reads files from the Android SDK, which is unfree and
  # has a licence to accept. The consumer's `pkgs` config has to accept both.
  pkgs ? import npins.nixpkgs {inherit system;},
  rust-overlay ? npins.rust-overlay,
  # The workspace's modules by name, so `import workspace.cargo-nix` reads cargo-nix's default.nix.
  # Checked out on its own, they are this folder and the modules josh links into ./.workspace.
  workspace ?
    import ./.nix/workspace.nix {
      top = ./.;
      inherit (pkgs) lib;
    },
  # Only cargo-nix's library functions are used, so the modules can build tetherd with another
  # `pkgs` of the same system.
  cargo-nix ? import workspace.cargo-nix {inherit npins pkgs;},
}: let
  build = pkgs: import ./nix/lib/build.nix {inherit pkgs rust-overlay cargo-nix;};

  # The modules and the overlay build from tether's nixpkgs with the user's config, which holds
  # their acceptance of the Android SDK's licence. A `pkgs` with the overlay applied carries the
  # build as `tetherBuild`, which is reused.
  buildFor = pkgs':
    pkgs'.tetherBuild or (build (
      import pkgs.path {
        inherit (pkgs'.stdenv.hostPlatform) system;
        inherit (pkgs') config;
      }
    ));
in
  import ./nix/modules {inherit buildFor;}
  // {
    inherit (build pkgs) packages;
  }
