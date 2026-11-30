# A workspace crate built once for each side, with each side's own
# features, and a proc-macro used inside a build script.
{
  workspace,
  prints,
  ...
}: {
  facts = {
    "each side gets its own features" = let
      resolution = workspace.resolve {package = "app";};
    in
      resolution.target."shared-0.1.0" == ["target-side"] && resolution.host."shared-0.1.0" == ["host-side"];

    # Cargo resolves a selected proc-macro for the target too.
    "a selected proc-macro adds its dependencies' features to the target side" =
      (workspace.resolve {workspace = true;}).target."shared-0.1.0"
      == [
        "host-side"
        "target-side"
      ];
  };

  checks.runs = prints "${workspace.build {package = "app";}}/bin/app" "macro host shared target build-script host";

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
        tests = true;
      };
    }
    {
      arguments = {
        packages = ["macros"];
        tests = true;
      };
    }
    {
      arguments = {
        workspace = true;
      };
    }
    {
      arguments = {
        workspace = true;
        tests = true;
      };
    }
    {
      arguments = {
        workspace = true;
        tests = true;
      };
      cross = true;
    }
  ];

  # Targets, compared with the roots of cargo's unit graph.
  selection = [
    "build --workspace"
    "test --workspace"
    "test -p macros"
  ];
}
