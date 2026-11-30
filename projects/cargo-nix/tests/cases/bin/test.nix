# The smallest package: one binary.
{
  workspace,
  prints,
  source,
  ...
}: let
  hello = workspace.build {package = "hello";};
in {
  checks.runs = prints "${hello}/bin/hello" "hello";

  facts."src finds the package from its Cargo.toml" = (workspace.build {src = source;}).drvPath == hello.drvPath;
}
