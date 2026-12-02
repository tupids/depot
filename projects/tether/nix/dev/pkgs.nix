{
  nixpkgs,
  npins,
  workspace,
  rust-overlay,
  mkDprint,
  system,
  ...
} @ deps: let
  build = pkgs:
    import ../lib/build.nix {
      inherit pkgs rust-overlay;
      cargo-nix = import workspace.cargo-nix {inherit npins pkgs;};
    };

  # Building tetherd reads files from the Android SDK, which is unfree and
  # has a licence to accept. The dev shell, the checks and the flake's
  # packages accept it, for the people working on tether.
  pkgs = import nixpkgs {
    inherit system;
    config = {
      allowUnfree = true;
      android_sdk.accept_license = true;
    };
    overlays = [(final: _: {tetherBuild = build final;})];
  };
in {
  inherit pkgs;

  tether =
    pkgs.tetherBuild
    // {
      dprint = import ./dprint.nix {
        inherit pkgs mkDprint;
        pins = deps;
        inherit (pkgs.tetherBuild.rust-workspace) rust;
      };
    };
}
