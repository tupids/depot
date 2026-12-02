# Every argument falls back to the pins in ./.nix/npins, which this folder has when it is checked
# out on its own.
{
  npins ? import ./.nix/npins,
  system ? builtins.currentSystem,
  pkgs ? import npins.nixpkgs {inherit system;},
  rust-overlay ? npins.rust-overlay,
}: let
  build = import ./nix/build.nix {inherit pkgs rust-overlay;};
in
  build.lib // {inherit (build) packages;}
