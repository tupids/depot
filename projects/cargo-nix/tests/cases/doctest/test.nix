# Documentation tests: compiled in one derivation, run in another.
{
  workspace,
  fails,
  ...
}: let
  test = arguments: workspace.test ({package = "docs";} // arguments);
in {
  facts = {
    "doctests run when no target is chosen" = (test {}).doctest != null;
    "doc = true runs only the doctests" = let
      only = test {doc = true;};
    in
      only.doctest != null && only.libTest == null && only.tests == {};
    "choosing another target leaves doctests out" = (test {lib = true;}).doctest == null;
    "a build never compiles doctests" =
      (workspace.build {
        package = "docs";
        tests = true;
      }).doctest
      == null;
    "a package without a lib has no doctests to run" = fails (workspace.test {
      package = "tool";
      doc = true;
    });
  };

  checks.run = test {doc = true;};

  # A standalone doctest is started by the doctest executable, through the
  # emulator as well.
  crossChecks.run = workspace.toolchain.cross.test {
    package = "docs";
    doc = true;
  };

  mainPackage = "docs";

  # Targets, compared with the roots of cargo's unit graph.
  selection = [
    "test"
    "test --workspace"
  ];
}
