# The way a plan holds what an author writes, and where it was written.
# `native` makes the plan's value for one of nix's own kinds of value.
{native}: let
  inherit
    (builtins)
    isAttrs
    isList
    isString
    isPath
    isFunction
    attrNames
    mapAttrs
    concatMap
    concatLists
    genList
    elemAt
    length
    filter
    head
    toJSON
    fromJSON
    unsafeDiscardStringContext
    unsafeGetAttrPos
    ;
in rec {
  # Stands on both sides of a value brawl made once it is put in a string.
  # Nobody types this character, so text an author wrote is never taken for one.
  mark = fromJSON ''"\u0001"'';

  inText = v: "${mark}${toJSON (write v)}${mark}";

  # The names below start with the mark, so no field an author writes has one.

  # The set an author wrote, kept once brawl has replaced its fields.
  from = "${mark}from";

  # What the repository has for each system, such as its `pkgs`.
  host = "${mark}host";

  # A function that comes with `host`.
  call = "${mark}call";

  # The count of functions of one value that a part is inside, by the name
  # of the value.
  depth = "${mark}depth";

  # The fields an author wrote, without the ones brawl keeps next to them.
  fields = v: removeAttrs v ["__functor" from host];

  # --------------------------------------------------------------- writing

  write = v:
    if isAttrs v
    then
      if v ? _ser
      then mapAttrs (_: write) v._ser
      else if v.type or null == "derivation"
      then
        native "derivation" {
          drvPath = unsafeDiscardStringContext v.drvPath;
          inherit (v) name system;
        }
      else if v ? outPath
      then writeString "${v}"
      else mapAttrs (_: write) (fields v)
    else if isList v
    then map write v
    # A function is only called where the schema says what to hand it.
    else if isFunction v
    then native "function" (attrNames (builtins.functionArgs v))
    else if isString v
    then writeString v
    else if isPath v
    then writeString "${v}"
    else v;

  # A string with values brawl made in it becomes its parts, in order. One
  # that names store paths keeps what has to be built for them to exist,
  # since the plan is read where nothing has been built.
  writeString = s: let
    context = attrNames (builtins.getContext s);
    parts = map (p:
      if isList p
      then fromJSON (head p)
      else p)
    (filter (p: p != "") (builtins.split "${mark}([^${mark}]+)${mark}" (unsafeDiscardStringContext s)));
    # A string that is one value brawl made is still text. A value that
    # is missing is then an empty argument, and not one that is left out.
    text =
      if !(builtins.any isAttrs parts)
      then unsafeDiscardStringContext s
      else native "interpolation" parts;
  in
    if context == []
    then text
    else native "text" {inherit text context;};

  # --------------------------------------------------------------- sources

  # The place each part of a plan was written, by its JSON pointer
  # (RFC 6901). Nix knows the place of an attribute and of nothing smaller,
  # so a part without one is shown at the nearest part around it.
  sources = at: v:
    if isList v
    then concatLists (genList (i: sources (at ++ [(toString i)]) (elemAt v i)) (length v))
    else if !isAttrs v || v ? outPath
    then []
    else if v ? _ser
    then sources at v._ser
    else
      concatMap
      (k: let
        pos = position k v;
      in
        (
          if pos == null || builtins.elem pos.file own
          then []
          else [
            {
              name = pointer (at ++ [k]);
              value = place pos;
            }
          ]
        )
        ++ sources (at ++ [k]) v.${k})
      (attrNames (fields v));

  # The place an attribute was written. Nix forgets it once the attribute's
  # value is replaced, and the set the author wrote knows it then.
  position = k: v: let
    now = unsafeGetAttrPos k v;
  in
    if now == null && v ? ${from}
    then unsafeGetAttrPos k v.${from}
    else now;

  # An attribute brawl made was written in one of these, which is no place
  # for an author to look.
  own = map toString [./values.nix ./plan.nix];

  pointer = path: builtins.concatStringsSep "" (map (k: "/" + builtins.replaceStrings ["~" "/"] ["~0" "~1"] k) path);

  # A file of a flake is in the store, and is named as it is in the repository.
  place = pos: let
    inStore = builtins.match "/nix/store/[^/]+/(.*)" pos.file;
  in {
    path = pos.file;
    file =
      if inStore == null
      then pos.file
      else head inStore;
    inherit (pos) line column;
  };
}
