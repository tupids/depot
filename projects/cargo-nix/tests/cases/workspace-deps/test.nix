# Settings and dependencies inherited from the workspace.
{
  workspace,
  prints,
  ...
}: {
  checks.runs = prints "${workspace.build {package = "app";}}/bin/app" "0.3.0";
}
