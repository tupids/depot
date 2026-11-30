{
  pkgs,
  naersk,
  bench,
  ...
}: let
  release = {
    src,
    rustc,
  }:
    (pkgs.callPackage naersk {
      inherit rustc;
      inherit (pkgs) cargo;
    }).buildPackage {
      inherit src;
    };
in {
  actions = {
    fetch-deps = bench.nixFetchDeps {derivation = release;};
    instantiate = bench.nixInstantiate release;
    build = bench.nixBuild release;
  };
}
