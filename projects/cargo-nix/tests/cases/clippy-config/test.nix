# Clippy's configuration is given to the command. A clippy.toml in the
# workspace is not read: this one allows two arguments, and `sum` takes three.
{
  pkgs,
  workspace,
  ...
}: {
  checks = {
    not-read = workspace.clippy {package = "app";};
    given =
      pkgs.testers.testBuildFailure
      (workspace.clippy {
        package = "app";
        config = ./clippy.toml;
      }).lib;
  };
}
