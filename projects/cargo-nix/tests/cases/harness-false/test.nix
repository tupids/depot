# A test with `harness = false`, which is a plain program.
{workspace, ...}: {
  checks = {
    tests = workspace.test {package = "app";};

    # nextest cannot list a test that does not answer `--list`, under cargo
    # too, so it is left out by its binary name and the lib's tests run.
    nextest = workspace.nextest {
      package = "app";
      flags = [
        "-E"
        "not binary(plain)"
      ];
    };
  };

  mainPackage = "app";

  # Targets, compared with the roots of cargo's unit graph.
  selection = [
    "build --tests"
    "test"
    "test --test plain"
  ];
}
