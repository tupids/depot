# What a build script can print besides cfgs, environment and metadata, and
# what it is told about the target's rustflags.
{
  pkgs,
  cargo-nix,
  source,
  workspace,
  prints,
  ...
}: let
  withFlags = cargo-nix.fromCargoLock {
    src = source;
    cargoNix = source + "/Cargo.nix";
    toolchain = {
      inherit pkgs;
      host.rustflags = [
        "--cfg"
        "from_toolchain"
      ];
    };
  };
in {
  checks = {
    warning = prints "${workspace.build {package = "warns";}}/bin/warns" "built";

    error = pkgs.testers.testBuildFailure (workspace.crates {package = "fails";}).buildScript;

    cdylib-link-arg = pkgs.runCommand "cdylib-link-arg" {nativeBuildInputs = [pkgs.binutils];} ''
      readelf --dynamic ${workspace.build {package = "soname";}}/lib/libsoname.so | grep -q "Library soname: \\[libcustom.so\\]"
      touch $out
    '';

    rustflags = prints "${withFlags.build {package = "flags";}}/bin/flags" "--cfg|from_toolchain";
    no-rustflags = prints "${workspace.build {package = "flags";}}/bin/flags" "";
  };
}
