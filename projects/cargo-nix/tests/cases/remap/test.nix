# Member sources show their workspace paths, as under cargo, unless asked
# not to.
{
  pkgs,
  lib,
  cargo-nix,
  toolchain,
  source,
  workspace,
  prints,
  fails,
  ...
}: let
  remapped = unit: lib.elem "--remap-path-prefix" unit.rustcArgs;
  real = cargo-nix.fromCargoLock {
    src = source;
    cargoNix = source + "/Cargo.nix";
    inherit toolchain;
    remapMemberPaths = false;
  };

  # Only the manifest and the code, so the tests next to them are not part of
  # what gets built.
  filtered = (workspace.extend {
    crates.app.src = lib.fileset.toSource {
      root = source + "/crates/app";
      fileset = lib.fileset.unions [
        (source + "/crates/app/Cargo.toml")
        (source + "/crates/app/src")
      ];
    };
  }).build {package = "app";};
in {
  facts = {
    "a call refuses a filtered source" = fails (workspace.build {
      src = lib.fileset.toSource {
        root = source + "/crates/app";
        fileset = source + "/crates/app";
      };
    });
    "a call takes a plain path naming the member" =
      (workspace.build {src = source + "/crates/app";}).drvPath == (workspace.build {package = "app";}).drvPath;
    "a changed source reaches a crate built as a dependency" = let
      onlyPaths = lib.fileset.toSource {
        root = source + "/crates/paths";
        fileset = source + "/crates/paths";
      };
      changed = workspace.extend {crates.paths.src = onlyPaths;};
    in
      (changed.crates {package = "app";}).transitive."paths-0.1.0".src == onlyPaths;

    "member paths are remapped by default" = remapped (workspace.build {package = "app";}).bins.app;
    "remapMemberPaths = false leaves a member's paths" = !remapped (real.build {package = "app";}).bins.app;
    "remapMemberPaths = false leaves every member's paths" =
      !remapped (real.crates {package = "app";}).transitive."paths-0.1.0".lib;
  };

  checks = {
    runs = prints "${workspace.build {package = "app";}}/bin/app" "crates/paths/src/lib.rs";
    tests = workspace.test {package = "app";};

    filtered-source = pkgs.runCommand "filtered-source" {} ''
      test ! -e ${filtered.bins.app.env.CARGO_MANIFEST_DIR}/tests
      [[ $(${filtered}/bin/app) == crates/paths/src/lib.rs ]]
      touch $out
    '';
  };
}
