# Evaluates cargo's cfg expressions, such as `cfg(all(unix, target_arch =
# "x86_64"))`, against a cfg set in the shape of nix/toolchain/targets.nix: `names` for
# bare flags and `values` for keys with values. The grammar is cargo's:
#
#   expression = name | name "=" string | all(list) | any(list) | not(expression)
#   list       = expression ("," expression)* ","?
{lib}: let
  # The tokens of an expression: names, strings, and the characters ( ) , =.
  # Anything between them besides spaces is an error.
  tokenize = text: let
    pieces = builtins.split "([A-Za-z_][A-Za-z0-9_]*|\"[^\"]*\"|[(),=])" text;
    stray = lib.filter (piece: lib.isString piece && builtins.match "[[:space:]]*" piece == null) pieces;
  in
    assert lib.assertMsg (stray == []) "cargo-nix: cannot read `${lib.head stray}` in the cfg expression `${text}`";
      map lib.head (lib.filter lib.isList pieces);

  isName = token: builtins.match "[A-Za-z_][A-Za-z0-9_]*" token != null;
  isString = token: lib.hasPrefix "\"" token;
  unquote = token: lib.removeSuffix "\"" (lib.removePrefix "\"" token);

  expect = text: wanted: tokens:
    assert lib.assertMsg (tokens != [] && lib.head tokens == wanted)
    "cargo-nix: expected `${wanted}` in the cfg expression `${text}`";
      lib.tail tokens;

  # Each parser takes the remaining tokens and returns the predicate it read,
  # as a function of a cfg set, and the tokens after it.
  parseExpression = text: tokens: let
    head = lib.head tokens;
    rest = lib.tail tokens;
    next =
      if rest == []
      then null
      else lib.head rest;
  in
    assert lib.assertMsg (tokens != [] && isName head) "cargo-nix: expected a name in the cfg expression `${text}`";
      if next == "(" && lib.elem head ["all" "any" "not"]
      then let
        list = parseList text (lib.tail rest);
        operands = list.predicates;
      in
        assert lib.assertMsg (head != "not" || lib.length operands == 1)
        "cargo-nix: `not` takes one expression in the cfg expression `${text}`"; {
          predicate =
            if head == "all"
            then cfg: lib.all (operand: operand cfg) operands
            else if head == "any"
            then cfg: lib.any (operand: operand cfg) operands
            else cfg: !(lib.head operands) cfg;
          inherit (list) tokens;
        }
      else if next == "="
      then let
        value = lib.elemAt rest 1;
      in
        assert lib.assertMsg (lib.length rest >= 2 && isString value)
        "cargo-nix: expected a string after `${head} =` in the cfg expression `${text}`"; {
          predicate = cfg: lib.elem (unquote value) (cfg.values.${head} or []);
          tokens = lib.drop 2 rest;
        }
      else {
        predicate = cfg: lib.elem head cfg.names;
        tokens = rest;
      };

  # Expressions separated by commas up to the closing parenthesis, which may
  # follow a trailing comma.
  parseList = text: tokens:
    if tokens != [] && lib.head tokens == ")"
    then {
      predicates = [];
      tokens = lib.tail tokens;
    }
    else let
      first = parseExpression text tokens;
      after = first.tokens;
      separated = after != [] && lib.head after == ",";
      others =
        if separated
        then parseList text (lib.tail after)
        else {
          predicates = [];
          tokens = expect text ")" after;
        };
    in {
      predicates = [first.predicate] ++ others.predicates;
      inherit (others) tokens;
    };
in {
  # True when `text`, written `cfg(...)` as in a table key, holds for `cfg`.
  matches = text: cfg: let
    tokens = tokenize text;
    inner = expect text "(" (expect text "cfg" tokens);
    parsed = parseExpression text inner;
  in
    assert lib.assertMsg (expect text ")" parsed.tokens == []) "cargo-nix: unexpected text after the cfg expression `${text}`";
      parsed.predicate cfg;
}
