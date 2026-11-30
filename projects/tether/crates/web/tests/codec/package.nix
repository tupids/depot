{
  pkgs,
  workspace,
  targets,
  wasm-bindgen-cli,
}: let
  inherit (targets) wasm;

  # Shared by the nix build and dev.
  bindgen = module: to: ''
    wasm-bindgen --target nodejs --out-name codec --out-dir ${to} ${module}
  '';

  test-codec =
    pkgs.runCommand "tether-test-codec" {nativeBuildInputs = [wasm-bindgen-cli];}
    (bindgen "${workspace.wasm.build {package = "test-codec";}}/lib/libtest_codec.wasm" "$out");
in {
  packages = {inherit test-codec;};

  # See nix/flake/dev.nix. The argument is nix/lib/dev-helpers.nix.
  dev = {
    built,
    out,
    ...
  }:
    built "test-codec" {
      command = ''
        ${wasm.build "test-codec"}
        rm -rf target/tmp/codec
        ${bindgen "${wasm.output}/test_codec.wasm" "target/tmp/codec"}
      '';
      from = "target/tmp/codec";
      to = out "codec";
      sources = workspace.watched "test-codec";
    };
}
