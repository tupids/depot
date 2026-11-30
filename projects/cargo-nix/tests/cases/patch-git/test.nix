# `[patch]` replacing a git dependency with a local copy.
{
  workspace,
  prints,
  ...
}: {
  facts."the patch replaces the git package" =
    (workspace.crates {package = "app";}).transitive."cfg-if-1.0.0".package.source.type == "path";

  checks.runs = prints "${workspace.build {package = "app";}}/bin/app" "patched true";

  oracle = [{arguments.packages = ["app"];}];
}
