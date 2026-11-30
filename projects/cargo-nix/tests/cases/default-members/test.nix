# `default-members`: what a call that selects nothing builds, as a plain
# `cargo build` at the root does.
{
  lib,
  workspace,
  prints,
  ...
}: {
  facts."selecting nothing selects the default members" =
    lib.attrNames (workspace.build {}).packages
    == [
      "a"
      "b"
    ];

  checks.bins = prints "ls ${workspace.build {}}/bin" "a\nb";

  oracle = [{arguments = {};}];

  selection = [
    "build"
    "test"
    "build --workspace"
  ];
}
