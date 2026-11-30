# ring, whose build script compiles C and assembly with the cc crate.
{
  workspace,
  prints,
  ...
}: {
  checks.runs = prints "${workspace.build {package = "app";}}/bin/app" "05";

  oracle = [{arguments.packages = ["app"];}];
}
