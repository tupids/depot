# Omicron is a large real workspace for testing at scale, described in README.md. Building it
# compiles thousands of derivations, so its builds are packages of a module of their own and none
# of them is a check or a build job.
{
  module = {inputs, ...}: {
    perSystem = {pkgs, ...}: let
      inherit (inputs) rust-overlay advisory-db;
      cargo-nix = (import ../../nix/build.nix {inherit pkgs rust-overlay advisory-db;}).lib;
      src = import ./source.nix;
      cargo = import ./workspace.nix {inherit pkgs cargo-nix;};
    in {
      packages = {
        build = cargo.build {workspace = true;};
        check = cargo.check {workspace = true;};
        clippy = cargo.clippy {
          workspace = true;
          config = "${src}/clippy.toml";
        };
        is-current = cargo.cargoNixCheck;
        deterministic = cargo.checkDeterministic {workspace = true;};
      };
    };
  };
}
