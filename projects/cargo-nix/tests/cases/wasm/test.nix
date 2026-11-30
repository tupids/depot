# A Leptos client-side app, built for the browser with nixpkgs' own rustc.
{
  pkgs,
  cargo-nix,
  source,
  ...
}: let
  # A target without a package set: nixpkgs' rustc links it with wasm-ld,
  # and nothing C is needed.
  workspace =
    (cargo-nix.fromCargoLock {
      src = source;
      cargoNix = source + "/Cargo.nix";
      toolchain = {
        inherit pkgs;
        targets.wasm.triple = "wasm32-unknown-unknown";
      };
    }).toolchain.wasm;

  # Records what the crates module is told about the crate it changes.
  seen =
    ((workspace.extend {
        crates = {
          pkgs,
          target,
          ...
        }: {
          leptos-app.default.env.SEEN = "${
            if pkgs == null
            then "no-pkgs"
            else "pkgs"
          } ${target}";
        };
      }).build {
        package = "leptos-app";
      }).bins.leptos-app.env.SEEN;
in {
  facts = {
    "a wasm program is named as cargo names it" =
      (workspace.build {package = "leptos-app";}).meta.mainProgram == "leptos-app.wasm";
    "the crates module is given no pkgs for a target without a package set, and the target's name" = seen == "no-pkgs wasm";
  };

  # The wasm-bindgen tool has to be the release the app's wasm-bindgen crate
  # is locked to. It only accepts a module that crate produced.
  checks.bindgen = pkgs.runCommand "bindgen" {nativeBuildInputs = [pkgs.wasm-bindgen-cli_0_2_130];} ''
    wasm-bindgen --target web --out-dir $out ${workspace.build {package = "leptos-app";}}/bin/leptos-app.wasm
    test -s $out/leptos-app_bg.wasm
    test -s $out/leptos-app.js
  '';
}
