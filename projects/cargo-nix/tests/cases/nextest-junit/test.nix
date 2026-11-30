# nextest with `junit = true`: the report builds whatever the tests do, and
# the check fails only when they failed.
{
  pkgs,
  workspace,
  ...
}: let
  tests = workspace.nextest {
    package = "app";
    junit = true;
  };
in {
  checks = {
    report = pkgs.runCommand "report" {} ''
      report=${tests.report}
      [[ $(< $report/exit-code) != 0 ]]
      grep -q 'name="tests::passes"' $report/junit.xml
      grep -q 'name="tests::fails"' $report/junit.xml
      grep -q '<failure' $report/junit.xml
      touch $out
    '';

    verdict = pkgs.testers.testBuildFailure tests;
  };
}
