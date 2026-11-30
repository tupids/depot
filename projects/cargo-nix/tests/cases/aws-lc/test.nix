# aws-lc-rs, whose aws-lc-sys build script compiles a large C library.
{
  workspace,
  prints,
  ...
}: {
  checks.runs = prints "${workspace.build {package = "app";}}/bin/app" "05";

  oracle = [{arguments.packages = ["app"];}];
}
