# A dev-dependency cycle: shared's tests depend on app, which depends on
# shared.
{workspace, ...}: {
  checks = {
    tests = workspace.test {package = "shared";};
    workspace-tests = workspace.test {workspace = true;};
  };

  # Features, compared with cargo's unit graph.
  oracle = [
    {
      arguments = {
        packages = ["shared"];
        tests = true;
      };
    }
    {
      arguments = {
        workspace = true;
        tests = true;
      };
    }
  ];
}
