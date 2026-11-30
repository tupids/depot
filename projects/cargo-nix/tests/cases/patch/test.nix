# `[patch.crates-io]` replacing a crates.io package with a local copy.
{
  workspace,
  prints,
  ...
}: {
  facts."the patch replaces the crates.io package" =
    (workspace.crates {package = "app";}).transitive."scopeguard-1.2.0".package.source.type == "path";

  checks.runs = prints "${workspace.build {package = "app";}}/bin/app" "patched true";

  # Features, compared with cargo's unit graph.
  oracle = [
    {
      arguments = {
        packages = ["app"];
      };
    }
  ];
}
