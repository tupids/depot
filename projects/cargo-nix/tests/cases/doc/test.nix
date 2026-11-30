# Documentation: one derivation per crate, then a merge of the pages they
# share.
{
  pkgs,
  workspace,
  ...
}: let
  check = name: arguments: script:
    pkgs.runCommand name {} ''
      doc=${workspace.doc arguments}
      ${script}
      touch $out
    '';
in {
  checks = {
    # The crate list comes from the merge, so finding the dependency in it
    # shows the per-crate parts were combined.
    merged = check "merged" {package = "app";} ''
      test -e $doc/app/index.html
      test -e $doc/dep/index.html
      grep -q '"dep"' $doc/crates.js
    '';

    no-deps =
      check "no-deps" {
        package = "app";
        noDeps = true;
      } ''
        test -e $doc/app/index.html
        test ! -e $doc/dep
      '';

    json =
      check "json" {
        package = "app";
        noDeps = true;
        json = true;
      } ''
        grep -q '"format_version"' $doc/app.json
      '';
  };
}
