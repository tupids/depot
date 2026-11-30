# `[replace]`, the older form of `[patch]`.
{
  workspace,
  prints,
  ...
}: {
  checks.runs = prints "${workspace.build {package = "app";}}/bin/app" "replaced true";

  oracle = [{arguments.packages = ["app"];}];
}
