# One entry for each thing the engine promises, true when it holds. Every
# file here apart from this one, `fixtures.nix` and `example.nix` is a set
# of tests, and a test is named `<file>/<test>`.
{
  plan,
  hello,
}: let
  fixtures = import ./fixtures.nix {inherit plan hello;};
  files = builtins.filter (f: !(builtins.elem f ["default.nix" "fixtures.nix" "example.nix"])) (builtins.attrNames (builtins.readDir ./.));
  testsIn = file: let
    tests = import (./. + "/${file}") fixtures;
    name = builtins.head (builtins.match "(.*)\\.nix" file);
  in
    map (test: {
      name = "${name}/${test}";
      value = tests.${test};
    }) (builtins.attrNames tests);
in
  builtins.listToAttrs (builtins.concatMap testsIn files)
