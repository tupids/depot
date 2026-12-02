{
  pkgs,
  cargo-nix,
  rust-overlay,
}: let
  inherit (pkgs) lib;

  targets = import ./targets.nix {inherit pkgs;};
  android = import ./android.nix {inherit pkgs;};
  rust-workspace = import ./toolchain.nix {
    inherit pkgs targets android;
    inherit cargo-nix rust-overlay;
  };

  android-helper = import ../../crates/android/package.nix {inherit pkgs android;};
  codec = import ../../crates/web/tests/codec/package.nix {
    inherit pkgs rust-workspace targets;
    inherit (web) wasm-bindgen-cli;
  };
  vcam = import ../../crates/vcam/package.nix {inherit rust-workspace targets;};
  web = import ../../crates/web/package.nix {
    inherit pkgs rust-workspace targets;
    inherit (codec.packages) test-codec;
  };
  server = import ../../crates/server/package.nix {
    inherit
      pkgs
      rust-workspace
      targets
      android
      ;
    inherit (web.packages) web;
    inherit (vcam.packages) vcam;
    inherit (android-helper.packages) helper;
  };

  # Each gives its `packages`, its `checks` if it has any, and as `dev` the
  # processes that build and run it in the working tree.
  components =
    {inherit android-helper codec web server;}
    # The camera shim is for Linux's V4L2 only.
    // lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {inherit vcam;};
in {
  inherit
    cargo-nix
    rust-workspace
    targets
    android
    components
    ;

  packages =
    lib.concatMapAttrs (_: component: component.packages) components
    # The modules default to this SDK, and dev's tetherd runs emulators from it.
    // {android-sdk = android.sdk;};
}
