# Two versions of one crate, one of them under another name.
{
  lib,
  workspace,
  prints,
  ...
}: {
  facts."both versions are built" =
    lib.length (
      lib.filter (key: lib.hasPrefix "cfg-if-" key) (
        lib.attrNames (workspace.crates {package = "app";}).transitive
      )
    )
    == 2;

  checks.runs = prints "${workspace.build {package = "app";}}/bin/app" "new old";

  # Features, compared with cargo's unit graph.
  oracle = [
    {
      arguments = {
        packages = ["app"];
      };
    }
  ];
}
