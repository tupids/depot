# Reading what rustc prints for `--print cfg`, as the target table holds it:
# the bare names in order, and every value of each key.
{lib}: rec {
  parse = text: let
    lines = lib.filter (line: line != "") (lib.splitString "\n" text);
    pairs = lib.filter (match: match != null) (map (builtins.match ''([^=]+)="(.*)"'') lines);
  in {
    names = lib.filter (line: !(lib.hasInfix "=" line)) lines;
    values = lib.foldl' (values: match: let
      key = lib.elemAt match 0;
    in
      values // {${key} = (values.${key} or []) ++ [(lib.elemAt match 1)];}) {}
    pairs;
  };

  # One rustc's cfg for one triple, read during evaluation from a derivation
  # that runs it.
  forTriple = {
    pkgs,
    rustc,
    triple,
  }:
    parse (builtins.readFile (pkgs.runCommand "rustc-cfg-${triple}" {nativeBuildInputs = [rustc];} ''
      rustc --print cfg --target ${lib.escapeShellArg triple} > $out
    ''));
}
