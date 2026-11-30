{
  pkgs,
  bench,
  ...
}: let
  shell = bench.shell {
    runtimeInputs = [
      pkgs.cargo
      pkgs.rustc
      pkgs.stdenv.cc
    ];
  };
in {
  actions = {
    fetch-deps = shell "cargo fetch --locked";
    instantiate = null;
    build = shell "cargo build --release --offline --locked -p ripgrep";
  };
}
