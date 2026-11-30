# A library whose macro output changes on every compile. checkDeterministic
# compiles its metadata twice and fails on it.
{
  pkgs,
  workspace,
  ...
}: {
  checks = {
    caught = pkgs.testers.testBuildFailure (workspace.checkDeterministic {package = "app";}).checks."app-0.1.0";
    # The metadata is compiled for the check even when nothing reads it.
    caught-without-pipelining = pkgs.testers.testBuildFailure ((workspace.extend {pipelining = false;}).checkDeterministic {package = "app";}).checks."app-0.1.0";
  };
}
