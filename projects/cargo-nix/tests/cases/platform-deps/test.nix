# Dependencies for one platform only, matched against the target.
{
  workspace,
  crossRunner,
  onArm,
  prints,
  ...
}: let
  crates = arguments: (workspace.crates ({package = "app";} // arguments)).transitive;
in {
  facts = {
    "a Windows-only dependency is left out" = !(crates {} ? "windows-only-0.1.0");
    "an aarch64-only dependency is in the build only on aarch64" = crates {} ? "arm-0.1.0" == onArm;
  };

  checks.runs = prints "${workspace.build {package = "app";}}/bin/app" (
    if onArm
    then "arm"
    else "other"
  );

  crossFacts."an aarch64-only dependency is in the other architecture's build only when that is aarch64" =
    (workspace.toolchain.cross.crates {package = "app";}).transitive ? "arm-0.1.0" == !onArm;

  crossChecks.runs =
    prints "${crossRunner} ${
      workspace.toolchain.cross.build {
        package = "app";
      }
    }/bin/app" (
      if onArm
      then "other"
      else "arm"
    );

  # Features, compared with cargo's unit graph.
  oracle = [
    {
      arguments = {
        packages = ["app"];
      };
    }
    {
      arguments = {
        packages = ["app"];
      };
      cross = true;
    }
  ];
}
