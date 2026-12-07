# UI tests: each file is compiled against the package as one of its tests and
# checked against its headers and annotations.
{
  pkgs,
  lib,
  workspace,
  fails,
  ...
}: let
  ui = workspace.uiTest {
    package = "shapes";
    dir = ./ui;
  };
  failing =
    (workspace.uiTest {
      package = "shapes";
      dir = ./failing;
    }).tests;

  # The test fails, and says why.
  failsWith = name: message:
    pkgs.runCommand "${name}-fails" {
      log = "${pkgs.testers.testBuildFailure failing.${name}}/testBuildFailure.log";
    } ''
      grep -qF ${lib.escapeShellArg message} "$log"
      touch $out
    '';
in {
  facts = {
    "each file is a test" = lib.attrNames ui.tests == ["expands" "mismatched" "runs" "warns"];
    "only a test that expands has an expansion" = ui.tests.expands ? expansion && !(ui.tests.warns ? expansion);
    "uiTest needs dir" = fails (workspace.uiTest {package = "shapes";});
    "uiTest refuses another command's argument" = fails (workspace.uiTest {
      package = "shapes";
      dir = ./ui;
      testArgs = [];
    });
  };

  checks = {
    inherit ui;
    unannotated = failsWith "unannotated" "rustc reported WARN `unused variable: `unused``";
    compiles = failsWith "compiles" "the test is `check-fail`, and it compiled";
    wrong = failsWith "wrong" "expected ERROR `something else` on line 2";
    unblessed = failsWith "unblessed" "no `unblessed.expanded.rs`";
    runs = failsWith "runs" "the test's tests failed";
  };
}
