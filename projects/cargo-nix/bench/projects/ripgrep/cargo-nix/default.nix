{
  pkgs,
  cargo-nix,
  bench,
  ...
}: let
  release = {
    src,
    rustc,
  }:
    (cargo-nix.fromCargoLock {
      inherit src;
      cargoNix = src + "/Cargo.nix";
      toolchain = {inherit pkgs rustc;};
      # rg includes its shell completions and help templates from flags/.
      crates.ripgrep.bin.rg.src = src + "/crates/core/flags";
    }).build {package = "ripgrep";};
in {
  files."Cargo.nix" = ./Cargo.nix;
  generate = bench.generateCargoNix;
  actions = {
    fetch-deps = bench.nixFetchDeps {
      derivation = release;
      generate = bench.generateCargoNix;
    };
    instantiate = bench.nixInstantiate release;
    build = bench.nixBuild release;
  };
}
