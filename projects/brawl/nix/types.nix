{ ... }:
let
  # A type is a name, its options, and a check on a known value.
  # Applying a type to an attrset narrows it: `string { pattern = "…"; }`.
  # Any type accepts `default`, which makes the argument optional.
  #
  # A value that is not known until the job runs (an input, another step's
  # output, a string with one of those in it) passes here and is checked
  # with the same function when it arrives.
  isLazy = v:
    (builtins.isAttrs v && v ? _lazy)
    || (builtins.isString v && builtins.length (builtins.split mark v) > 1);

  # Stands on both sides of a lazy value's path once it is put in a string.
  # It is a character nobody types, so text an author wrote, a `''${HOME}`
  # for a shell included, is never taken for one.
  mark = builtins.fromJSON ''"\u0001"'';

  mkType = { name, check, options ? { } }: {
    inherit name options;
    check = v: isLazy v || check options v;
    __functor = _: more: mkType {
      inherit name check;
      options = options // more;
    };
  };

  isPathLike = v: builtins.isPath v || builtins.isString v || v ? outPath;
in
{
  brawl.mark = mark;

  brawl.types = rec {

    # Scalars

    string = mkType {
      name = "string";
      check = { pattern ? null, ... }: v:
        builtins.isString v
        && (pattern == null || builtins.match pattern v != null);
    };

    int = mkType {
      name = "int";
      check = { min ? null, max ? null, ... }: v:
        builtins.isInt v
        && (min == null || v >= min)
        && (max == null || v <= max);
    };

    bool = mkType {
      name = "bool";
      check = _: builtins.isBool;
    };

    # enum { values = [ "stable" "beta" ]; default = "stable"; }
    enum = mkType {
      name = "enum";
      check = { values ? [ ], ... }: v: builtins.elem v values;
    };

    # Paths

    # A file or directory the step reads: a build, or a file another step
    # produced.
    path = mkType {
      name = "path";
      check = _: isPathLike;
    };

    # Containers

    list = elem: mkType {
      name = "list";
      check = _: v: builtins.isList v && builtins.all elem.check v;
    };

    attrs = elem: mkType {
      name = "attrs";
      check = _: v:
        builtins.isAttrs v
        && builtins.all elem.check (builtins.attrValues v);
    };

    # record { rev = string; workspace = optional path; }
    record = fields: mkType {
      name = "record";
      check = _: v:
        builtins.isAttrs v
        && builtins.all (n: fields ? ${n}) (builtins.attrNames v)
        && builtins.all
          (n: if v ? ${n} then fields.${n}.check v.${n} else fields.${n}.name == "optional")
          (builtins.attrNames fields);
    };

    optional = inner: mkType {
      name = "optional";
      check = _: v: v == null || inner.check v;
    };
  };
}
