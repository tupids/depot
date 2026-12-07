# Two versions of one crate, one of them under another name.
{
  lib,
  workspace,
  prints,
  fails,
  ...
}: let
  # cfg-if 1.0.5 from crates.io built from files of its own, as another project's copy would be.
  copied = files: (workspace.extend {crates."cfg-if-1.0.5".src = files;}).build {package = "app";};
in {
  facts = {
    "both versions are built" =
      lib.length (
        lib.filter (key: lib.hasPrefix "cfg-if-" key) (
          lib.attrNames (workspace.crates {package = "app";}).transitive
        )
      )
      == 2;
    "a crates.io crate takes files of the version Cargo.lock has" = !(fails (copied ./copies/locked));
    "a crates.io crate refuses files of another version" = fails (copied ./copies/other);
  };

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
