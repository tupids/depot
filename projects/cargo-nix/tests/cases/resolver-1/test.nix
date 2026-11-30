# Resolver 1 gives `shared` every feature any of its uses asks for, on the
# target and in the build script alike: from the normal, build, dev and
# Windows-only dependencies.
{
  workspace,
  prints,
  ...
}: {
  facts."resolver 1 unifies features across sides, dev-dependencies and platforms" = let
    resolution = workspace.resolve {package = "app";};
  in
    resolution.target."shared-0.1.0"
    == ["a" "b" "c" "d"]
    && resolution.host."shared-0.1.0" == ["a" "b" "c" "d"];

  checks.runs = prints "${workspace.build {package = "app";}}/bin/app" "a b c d | a b c d";

  # Features, compared with cargo's unit graph.
  oracle = [
    {arguments.packages = ["app"];}
    {
      arguments = {
        packages = ["app"];
        tests = true;
      };
    }
    {arguments.workspace = true;}
  ];
}
