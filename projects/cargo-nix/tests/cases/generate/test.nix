# Generating Cargo.nix during evaluation, and the sources it is made from.
{
  pkgs,
  lib,
  cargo-nix,
  toolchain,
  source,
  prints,
  fails,
  ...
}: let
  kept = lib.fileset.toList (lib.fileset.fromSource (cargo-nix.cleanRustSource (source + "/crates/app")));
in {
  facts = {
    "cleanRustSource keeps the manifests" = lib.elem (source + "/crates/app/Cargo.toml") kept;
    "cleanRustSource keeps the code" = lib.elem (source + "/crates/app/src/main.rs") kept;
    "cleanRustSource keeps only them" =
      kept
      == [
        (source + "/crates/app/Cargo.toml")
        (source + "/crates/app/src/lib.rs")
        (source + "/crates/app/src/main.rs")
      ];
    "a generated Cargo.nix has nothing to check" =
      fails
      (cargo-nix.fromCargoLock {
        src = source;
        cargoNix = cargo-nix.generateCargoNix;
        inherit toolchain;
      }).cargoNixCheck;
  };

  ifdChecks = {
    ifd = prints "${
      (cargo-nix.fromCargoLock {
        src = source;
        cargoNix = cargo-nix.generateCargoNix;
        inherit toolchain;
      }).build
      {package = "app";}
    }/bin/app" "app uses dep";

    # A skeleton made by the caller is used as it is.
    skeleton-is-current =
      (cargo-nix.fromCargoLock {
        src = cargo-nix.cleanMetadataSource {
          inherit pkgs;
          src = source;
        };
        cargoNix = source + "/Cargo.nix";
        inherit toolchain;
      }).cargoNixCheck;
  };
}
