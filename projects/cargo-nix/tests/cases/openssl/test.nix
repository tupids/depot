# openssl-sys, which needs the system's OpenSSL given to its build script.
{
  pkgs,
  workspace,
  prints,
  ...
}: let
  app = (workspace.extend {crates = import ./crates.nix;}).build {package = "app";};
in {
  checks = {
    runs = prints "${app}/bin/app" "OpenSSL 3";

    # Without crates.nix, the build script cannot find OpenSSL.
    needs-crates-module =
      pkgs.testers.testBuildFailure
      (workspace.crates {package = "app";}).transitive."openssl-sys-0.9.118".buildScript;
  };

  oracle = [{arguments.packages = ["app"];}];
}
