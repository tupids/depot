{
  pkgs,
  bench,
  ...
}: let
  release = {
    src,
    rustc,
  }:
    (import (src + "/Cargo.nix") {
      inherit pkgs;
      buildRustCrateForPkgs = cratePkgs: cratePkgs.buildRustCrate.override {inherit rustc;};
    }).workspaceMembers.ripgrep.build;
in {
  files."Cargo.nix" = ./Cargo.nix;
  generate = bench.generateCrate2nix;
  actions = {
    fetch-deps = bench.nixFetchDeps {
      derivation = release;
      generate = bench.generateCrate2nix;
    };
    instantiate = bench.nixInstantiate release;
    build = bench.nixBuild release;
  };
}
