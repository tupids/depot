# A crate resolved the same way is one derivation, whatever workspace it is
# in.
{
  cargo-nix,
  toolchain,
  source,
  ...
}: let
  load = name:
    cargo-nix.fromCargoLock {
      src = source + "/${name}";
      cargoNix = source + "/${name}/Cargo.nix";
      inherit toolchain;
    };
  itoa = name: (((load name).crates {package = name;}).transitive."itoa-1.0.19").lib.drvPath;
in {
  facts."two workspaces share a crate" = itoa "a" == itoa "b";

  checks = {
    a-is-current = (load "a").cargoNixCheck;
    b-is-current = (load "b").cargoNixCheck;
  };
}
