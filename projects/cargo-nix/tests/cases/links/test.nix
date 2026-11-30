# A build script reads what the build script of a `links` dependency
# printed.
{
  workspace,
  prints,
  ...
}: {
  checks.runs = prints "${workspace.build {package = "user";}}/bin/user" "answer 42";

  # Features, compared with cargo's unit graph.
  oracle = [
    {
      arguments = {
        packages = ["user"];
      };
    }
  ];
}
