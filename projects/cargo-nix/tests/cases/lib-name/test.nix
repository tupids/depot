# A library named apart from its package.
{
  pkgs,
  workspace,
  prints,
  ...
}: {
  checks = {
    runs = prints "${workspace.build {package = "tool";}}/bin/tool" "engine";
    tests = workspace.test {package = "tool";};
    doc = pkgs.runCommand "doc" {} ''
      test -e ${workspace.doc {package = "tool";}}/engine/index.html
      touch $out
    '';
  };

  mainPackage = "tool";

  # Targets, compared with the roots of cargo's unit graph.
  selection = [
    "build"
    "test"
  ];
}
