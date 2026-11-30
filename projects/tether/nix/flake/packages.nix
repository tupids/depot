# Builds every component from one `pkgs`. The other flake-parts modules in
# nix/flake get the result as the `tether` argument of their `perSystem`.
{
  inputs,
  lib,
  ...
}: let
  build = pkgs: let
    targets = import ../lib/targets.nix {inherit pkgs;};
    android = import ../lib/android.nix {inherit pkgs;};
    workspace = import ../lib/workspace.nix {
      inherit pkgs targets android;
      inherit (inputs) cargo-nix rust-overlay;
    };
    dprint = import ../lib/dprint.nix {inherit pkgs workspace;};

    android-helper = import ../../crates/android/package.nix {inherit pkgs android;};
    codec = import ../../crates/web/tests/codec/package.nix {
      inherit pkgs workspace targets;
      inherit (web) wasm-bindgen-cli;
    };
    vcam = import ../../crates/vcam/package.nix {inherit workspace targets;};
    web = import ../../crates/web/package.nix {
      inherit pkgs workspace targets;
      inherit (codec.packages) test-codec;
    };
    server = import ../../crates/server/package.nix {
      inherit
        pkgs
        workspace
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
      workspace
      targets
      android
      dprint
      components
      ;

    packages =
      lib.concatMapAttrs (_: component: component.packages) components
      # The SDK dev's tetherd runs emulators from, and the modules' default.
      // {android-sdk = android.sdk;};
  };
in {
  # The modules and the overlay build from tether's nixpkgs with the config of
  # whoever uses them, so that it says what they accepted. The flake's own
  # `pkgs` carries its build, which the NixOS test's machines share instead of
  # each evaluating nixpkgs and the crates again.
  _module.args.packagesFor = pkgs:
    (pkgs.tetherFlake or (build (
      import inputs.nixpkgs {
        inherit (pkgs.stdenv.hostPlatform) system;
        inherit (pkgs) config;
      }
    ))).packages;

  perSystem = {
    system,
    pkgs,
    tether,
    ...
  }: {
    # Building tetherd reads files from the Android SDK, which is unfree and
    # has a licence to accept. This flake's own outputs accept it, for the
    # people working on tether.
    _module.args.pkgs = import inputs.nixpkgs {
      inherit system;
      config = {
        allowUnfree = true;
        android_sdk.accept_license = true;
      };
      overlays = [(final: _: {tetherFlake = build final;})];
    };

    _module.args.tether = pkgs.tetherFlake;

    inherit (tether) packages;

    formatter = pkgs.writeShellScriptBin "fmt" ''
      exec ${lib.getExe tether.dprint} fmt "$@"
    '';
  };
}
