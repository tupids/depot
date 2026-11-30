# A crate on the 2024 edition.
{
  workspace,
  prints,
  ...
}: {
  checks.runs = prints "${workspace.build {package = "app";}}/bin/app" "3";
}
