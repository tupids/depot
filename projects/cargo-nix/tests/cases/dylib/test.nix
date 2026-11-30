# A library that is also a Rust dylib, built with pipelining on.
{
  pkgs,
  workspace,
  ...
}: {
  checks.dylib = pkgs.runCommand "dylib" {} ''
    ls ${(workspace.build {package = "shared";}).lib}/lib/libshared-*.so > /dev/null
    touch $out
  '';
}
