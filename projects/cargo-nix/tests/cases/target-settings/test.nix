# Cargo target settings away from their defaults. Each would break a build
# or a test if it were ignored.
{
  pkgs,
  workspace,
  ...
}: let
  doc = workspace.doc {package = "app";};
in {
  facts."default-run is the main program" = (workspace.build {package = "app";}).meta.mainProgram == "tool";

  checks = {
    # The tool's unit tests and the lib's doctest would fail if they ran.
    tests = workspace.test {package = "app";};
    benches = workspace.test {
      package = "app";
      benches = true;
    };

    # The bench program runs every benchmark, the harness-less one included.
    bench = pkgs.runCommand "bench" {} ''
      ${pkgs.lib.getExe (workspace.bench {package = "app";})} > output
      grep -q "manual bench ran" output
      touch $out
    '';

    library-example = pkgs.runCommand "library-example" {} ''
      test -e ${workspace.build {
        package = "app";
        examples = ["plugin"];
      }}/examples/libplugin.so
      touch $out
    '';

    doc-false = pkgs.runCommand "doc-false" {} ''
      test -e ${doc}/tool/index.html
      test ! -e ${doc}/hidden
      touch $out
    '';
  };

  mainPackage = "app";
  selection = [
    "build"
    "build --all-targets"
    "build --benches"
    "build --examples"
    "test"
    "test --all-targets"
    "test --benches"
    "test --bins"
    "test --bin tool"
    "test --lib"
    "bench"
  ];
}
