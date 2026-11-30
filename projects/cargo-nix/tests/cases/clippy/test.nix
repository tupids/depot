# Clippy with the workspace's `[lints]`, which allow `needless_return`.
{
  pkgs,
  workspace,
  ...
}: {
  checks = {
    passes = workspace.clippy {
      package = "app";
      allTargets = true;
    };

    # A flag that denies the lint again makes the check fail.
    fails-when-denied =
      pkgs.testers.testBuildFailure
      (workspace.clippy {
        package = "app";
        flags = ["-Dclippy::needless_return"];
      }).lib;
  };
}
