# cabin-ec: the USB-C charger as the Framework EC sees it, on the system bus,
# for the cabin Battery menu. Built from the crate next to this file.
# Cargo.nix is generated: rerun cargo-nix's generator after changing
# Cargo.toml or Cargo.lock.
{
  lib,
  pkgs,
  cargoNixLib,
}:
(cargoNixLib.fromCargoLock {
  src = ./.;
  cargoNix = ./Cargo.nix;
  toolchain.pkgs = pkgs;
}).build {
  package = "cabin-ec";
  meta = {
    description = "The Framework laptop's USB-C charger as its EC sees it, for the cabin panels";
    license = lib.licenses.gpl3Only;
    mainProgram = "cabin-ec";
  };
}
