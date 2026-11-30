# A member that reads a file beside its own directory is given a fileset
# holding both, copied as laid out in the workspace.
{
  pkgs,
  lib,
  source,
  workspace,
  prints,
  ...
}: let
  widened = workspace.extend {
    crates.app.src = lib.fileset.unions [
      (source + "/crates/app")
      (source + "/shared")
    ];
  };
in {
  checks = {
    runs = prints "${widened.build {package = "app";}}/bin/app" "read from beside the crate";
    # From its own directory alone, the file is missing.
    directory-fails = pkgs.testers.testBuildFailure (workspace.build {package = "app";}).bins.app;
  };
}
