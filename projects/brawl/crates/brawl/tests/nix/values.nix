# A value an author writes, as the plan holds it.
{
  whole,
  root,
  stepsOf,
  hello,
  drv,
  out,
  built,
  each,
  system,
  ...
}: let
  argsOf = args:
    (stepsOf ({step, ...} @ kit: {
      a = step {
        run = "sh";
        args =
          if builtins.isFunction args
          then args kit
          else args;
      };
    })).a.args;
in {
  derivation = (stepsOf ({step, ...}: {a = step {run = hello;};})).a.run == each built;
  storePathInText =
    argsOf ["${hello}/bin/hello"]
    == [
      {
        "$text" = {
          text = "${out}/bin/hello";
          builds = [drv];
        };
      }
    ];
  file = let arg = builtins.head (argsOf [./values.nix]); in arg."$text".builds == [arg."$text".text];
  dollarBraceIsText = argsOf ["\${HOME}"] == ["\${HOME}"];
  atIsText = argsOf ["@0123456789abcdef"] == ["@0123456789abcdef"];
  # A string that is one value brawl made is still text, so a value that
  # is missing is an empty argument and not one that is left out.
  oneValueInText = argsOf ({event, ...}: [event.sha "${event.sha}"]) == [{"$ref" = ["event" "sha"];} {"$concat" = [{"$ref" = ["event" "sha"];}];}];
  # A kind is made with the fields its `x-params` names, in order.
  types =
    (stepsOf ({
      step,
      types,
      ...
    }: {
      a = step {
        run = "sh";
        out = {
          l = types.list types.string;
          o = types.optional types.number;
          r = types.record {
            p = types.path;
            b = types.bool;
          };
          e = types.enum ["a" "b"];
          u = types.union {
            ok = types.string;
            err = types.int;
          };
          m = types.attrs types.int;
        };
      };
    })).a.out
    == {
      l = {
        type = "list";
        of.type = "string";
      };
      o = {
        type = "optional";
        of.type = "number";
      };
      r = {
        type = "record";
        fields = {
          p.type = "path";
          b.type = "bool";
        };
      };
      e = {
        type = "enum";
        values = ["a" "b"];
      };
      u = {
        type = "union";
        arms = {
          ok.type = "string";
          err.type = "int";
        };
      };
      m = {
        type = "attrs";
        of.type = "int";
      };
    };
  # A record is read by its fields, and a list of them by `map`.
  record =
    (stepsOf ({
      step,
      types,
      steps,
      ...
    }: {
      a = step {
        run = "sh";
        out.c = types.record {rev = types.string;};
      };
      b = step {
        run = "sh";
        args = [steps.a.c.rev];
      };
    })).b.args
    == [{"$ref" = ["steps" "a" "c" "rev"];}];
  # A build as the data of a step, and text a step reads back.
  operators =
    argsOf ({
      data,
      fromJson,
      types,
      event,
      ...
    }: [(data hello) (fromJson (types.list types.int) event.sha)])
    == [
      {"$data" = built;}
      {
        "$fromJson" = {
          type = {
            type = "list";
            of.type = "int";
          };
          text."$ref" = ["event" "sha"];
        };
      }
    ];
  version = (whole (_: {})).version == 3;

  # Nothing is checked here. A field nobody knows and a value of the wrong
  # type are written as they are, for the reader of the plan to refuse.
  asWritten =
    (stepsOf ({step, ...}: {
      a = step {
        run = "sh";
        netwrok = "yes";
      };
    })).a
    == {
      kind = "step";
      run = each "sh";
      netwrok = "yes";
    };
  unknownKind =
    (stepsOf (_: {
      a = {kind = "stepp";};
      b = "x";
    }))
    == {
      a.kind = "stepp";
      b = "x";
    };
  # brawl keeps the set an author wrote next to its fields, under a name
  # that is none of theirs.
  everyName =
    (stepsOf ({step, ...}: {
      a = step {
        run = "sh";
        env = {
          _from = "x";
          KEEP = "y";
        };
      };
    })).a.env
    == {
      _from = "x";
      KEEP = "y";
    };
  # A function where brawl has nothing to hand it is named, with its arguments.
  function =
    argsOf [
      ({
        a,
        b,
      }:
        a)
    ]
    == [{"$function" = ["a" "b"];}];
}
