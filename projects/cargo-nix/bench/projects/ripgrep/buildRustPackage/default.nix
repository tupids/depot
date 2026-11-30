{
  pkgs,
  bench,
  ...
}: let
  release = {
    src,
    rustc,
  }:
    (pkgs.makeRustPlatform {
      inherit rustc;
      inherit (pkgs) cargo;
    }).buildRustPackage {
      pname = "ripgrep";
      version = "16.0.0";
      inherit src;
      cargoLock.lockFile = src + "/Cargo.lock";
      doCheck = false;
    };
in {
  actions = {
    fetch-deps = bench.nixFetchDeps {derivation = release;};
    instantiate = bench.nixInstantiate release;
    build = bench.nixBuild release;
  };
}
