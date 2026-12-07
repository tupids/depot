# Both packages are at 0.1.0 in baseline/ and 0.1.1 here, a patch release.
# `additive` adds a function, which semver allows, and `removal` removes one.
{
  pkgs,
  cargo-nix,
  toolchain,
  workspace,
  ...
}: let
  baseline = cargo-nix.fromCargoLock {
    src = ./baseline;
    cargoNix = ./baseline/Cargo.nix;
    inherit toolchain;
  };
in {
  checks = {
    compatible = workspace.semverChecks {
      package = "additive";
      inherit baseline;
    };
    breaking = let
      failure = pkgs.testers.testBuildFailure (workspace.semverChecks {
        package = "removal";
        inherit baseline;
      });
    in
      pkgs.runCommand "breaking" {} ''
        grep -q function_missing ${failure}/testBuildFailure.log
        touch $out
      '';
  };
}
