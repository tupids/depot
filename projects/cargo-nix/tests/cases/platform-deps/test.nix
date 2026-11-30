# Dependencies for one platform only, matched against the target.
{
  workspace,
  armRunner,
  prints,
  ...
}: let
  crates = arguments: (workspace.crates ({package = "app";} // arguments)).transitive;
in {
  facts = {
    "a Windows-only dependency is left out" = !(crates {} ? "windows-only-0.1.0");
    "an aarch64-only dependency is left out of an x86_64 build" = !(crates {} ? "arm-0.1.0");
  };

  checks.runs = prints "${workspace.build {package = "app";}}/bin/app" "other";

  crossFacts."an aarch64-only dependency is in an aarch64 build" = (workspace.toolchain.arm.crates {package = "app";}).transitive ? "arm-0.1.0";

  crossChecks.runs = prints "${armRunner} ${
    workspace.toolchain.arm.build {
      package = "app";
    }
  }/bin/app" "arm";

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
