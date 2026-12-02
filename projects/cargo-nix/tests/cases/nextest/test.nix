# nextest runs the unit tests and the doctests, and keeps the reports its
# configuration asks for.
{
  pkgs,
  workspace,
  ...
}: {
  checks.report = pkgs.runCommand "report" {} ''
    report=${
      workspace.nextest {
        package = "app";
        config = ./.config/nextest.toml;
      }
    }/nextest/default/junit.xml
    grep -q 'answer_is_42' $report
    grep -q 'app::doc/doctests' $report
    touch $out
  '';

  # Without a configuration, `junit` turns the report on, and a passing run
  # offers it on the check's own output.
  checks.junit = pkgs.runCommand "junit" {} ''
    grep -q 'answer_is_42' ${workspace.nextest {
      package = "app";
      junit = true;
    }}/junit.xml
    touch $out
  '';

  crossChecks.run = workspace.toolchain.cross.nextest {
    package = "app";
  };
}
