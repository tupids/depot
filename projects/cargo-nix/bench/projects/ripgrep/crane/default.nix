{
  pkgs,
  crane,
  bench,
  ...
}: let
  release = {
    src,
    rustc,
  }: let
    craneLib = (crane.mkLib pkgs).overrideToolchain (pkgs.symlinkJoin {
      name = "rust";
      paths = [
        rustc
        pkgs.cargo
      ];
    });
    # The whole tree, since rg includes files that cleanCargoSource drops.
    args = {
      inherit src;
      strictDeps = true;
      doCheck = false;
    };
  in
    craneLib.buildPackage (args // {cargoArtifacts = craneLib.buildDepsOnly args;});
in {
  actions = {
    fetch-deps = bench.nixFetchDeps {derivation = release;};
    instantiate = bench.nixInstantiate release;
    build = bench.nixBuild release;
  };
}
