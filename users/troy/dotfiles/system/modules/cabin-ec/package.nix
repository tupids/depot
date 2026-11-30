# cabin-ec: the USB-C charger as the Framework EC sees it, on the system bus,
# for the cabin Battery menu. Built from the crate next to this file.
{
  lib,
  craneLib,
}: let
  # Shared by the dependencies' build and the crate's, so the deps stay cached.
  common = {
    pname = "cabin-ec";
    version = "0.1.0";

    src = lib.fileset.toSource {
      root = ./.;
      fileset = lib.fileset.unions [./Cargo.toml ./Cargo.lock ./src];
    };

    strictDeps = true;
  };
in
  craneLib.buildPackage (common
    // {
      cargoArtifacts = craneLib.buildDepsOnly common;

      meta = {
        description = "The Framework laptop's USB-C charger as its EC sees it, for the cabin panels";
        license = lib.licenses.gpl3Only;
        mainProgram = "cabin-ec";
      };
    })
