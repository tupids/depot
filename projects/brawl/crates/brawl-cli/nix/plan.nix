# Turns the rules of every project into a plan: plain data, no functions.
#
# `schema.json` is the format, which `brawl` writes next to this file from the
# types in `crates/brawl-rules`. This file names nothing of the plan. It follows the
# `x-` keywords of the schema, which `crates/brawl-rules/src/lib.rs` explains.
# Nothing is checked here, since `brawl plan` checks what this writes.
#
# Each project is its rules, a function of what rules are written with and
# of `systems`, the systems CI runs steps on. A function of one system is
# handed the name of the system, and what `args` gives for it: those of the
# plan, with those the rules return over them.
let
  inherit
    (builtins)
    isAttrs
    isFunction
    isList
    isString
    mapAttrs
    attrNames
    attrValues
    foldl'
    filter
    concatMap
    intersectAttrs
    functionArgs
    listToAttrs
    genList
    elemAt
    length
    head
    tail
    fromJSON
    readFile
    match
    ;

  schema = fromJSON (readFile ./schema.json);
  values = import ./values.nix {inherit native;};

  # ----------------------------------------------------------------- schema

  # Follows a `$ref`. A part that can be left out is written as the part or
  # null, and is read as the part.
  open = s:
    if s ? "$ref"
    then open (schema."$defs".${head (match "#/\\$defs/(.*)" s."$ref")} // removeAttrs s ["$ref"])
    else if s ? anyOf && length s.anyOf == 2 && elemAt s.anyOf 1 == {type = "null";}
    then open (head s.anyOf // removeAttrs s ["anyOf"])
    else s;

  keep = holds: a: removeAttrs a (filter (n: !holds a.${n}) (attrNames a));

  entry = s: name:
    s.properties.${
      name
    } or (
      if isAttrs (s.additionalProperties or null)
      then s.additionalProperties
      else {}
    );

  # The fields a kind fixes to one value, which tell the kinds of a part apart.
  fixed = s: mapAttrs (_: p: p.const) (keep (p: p ? const) (s.properties or {}));

  # schemars writes an enum with documented values as a `oneOf` of `enum`
  # and `const`.
  choices = s: let
    of = k:
      if k ? enum
      then k.enum
      else if k ? const
      then [k.const]
      else null;
  in
    if s ? enum
    then s.enum
    else if s ? oneOf && builtins.all (k: of k != null) s.oneOf
    then concatMap of s.oneOf
    else null;

  # A kind that has kinds of its own stands for them.
  kinds = s:
    concatMap (k: let
      o = open k;
    in
      if o ? oneOf || o ? anyOf
      then kinds o
      else [o]) (s.oneOf or s.anyOf or []);

  # A kind without a fixed field is the one whose required fields the value has.
  kindOf = s: v: let
    tagged = filter (k: let f = fixed k; in f != {} && intersectAttrs f v == f) (kinds s);
    plain = filter (k: fixed k == {} && k ? properties && builtins.all (name: v ? ${name}) (k.required or [])) (kinds s);
  in
    if !(s ? oneOf || s ? anyOf)
    then s
    else if !isAttrs v
    then {}
    else if tagged != []
    then head tagged
    else if plain != []
    then head plain
    else {};

  variants = concatMap kinds ([schema] ++ attrValues schema."$defs");

  # The fields the schema marks `x-nix`, each with what nix has under that name.
  own = s: have: mapAttrs (_: p: have.${p."x-nix"}) (keep (p: have ? ${p."x-nix" or ""}) (s.properties or {}));

  # The plan's value for one of nix's own kinds of value, such as a derivation.
  native = kind: have: let
    variant = head (filter (v: v."x-nix" or null == kind) variants);
    tag = head (attrNames variant.properties);
    payload = open variant.properties.${tag};
  in {
    ${tag} =
      if payload ? properties
      then own payload have
      else have;
  };

  # ----------------------------------------------------------------- values

  # A value that is only known once a job runs. `_ser` is what the plan
  # holds for it.
  made = ser: more: let
    self =
      methods self
      // more
      // {
        _ser = ser;
        __toString = values.inText;
      };
  in
    self;

  # Nix cannot make up a field that is asked for, so `shape` lists the
  # fields a reference has.
  ref = at: shape: let
    field = name: inner: ref (at ++ [name]) inner;
    self = made (native "reference" at) (mapAttrs field (removeAttrs shape marks) // {_shape = shape;});
  in
    self;

  # What a shape holds besides fields: the values a value can be, the arms
  # of a union, and the element of a list.
  marks = ["_values" "_arms" "_item"];

  shapeOf = v:
    if isAttrs v && v ? _shape
    then v._shape
    else if written v
    then mapAttrs (_: shapeOf) (values.fields v)
    else {};

  # The highest number a value has after `name/`, or 0.
  deepest = name: v:
    foldl' (most: part:
      if isList part && fromJSON (head part) > most
      then fromJSON (head part)
      else most)
    0
    (builtins.split "\"${name}/([0-9]+)\"" (builtins.toJSON v));

  set = names: f:
    listToAttrs (map (name: {
        inherit name;
        value = f name;
      })
      names);

  curry = n: f:
    if n == 0
    then f []
    else x: curry (n - 1) (xs: f ([x] ++ xs));
  zip = names: xs:
    listToAttrs (genList (i: {
      name = elemAt names i;
      value = elemAt xs i;
    }) (length names));

  # Calling the value again adds fields, as in `step { … } { network = true; }`.
  # `place` says where they go.
  extendable = finish: place: have: finish have // {__functor = _: more: extendable finish place (have // place have more);};
  asGiven = _: more: more;

  # A special value is held under one key. Any other has a field that says
  # its kind.
  form = variant: let
    tagged = fixed variant;
    tag = head (attrNames variant.properties);
    payload = open variant.properties.${tag};
  in
    if tagged != {}
    then {
      props = variant.properties;
      finish = have: tagged // have;
    }
    else {
      inherit payload;
      props = payload.properties or {};
      finish = held: made {${tag} = held;} {};
      like = held: made {${tag} = held;};
    };

  # A function for each special value that has an `x-fn`. `x-arms` and
  # `x-items` hand the author's functions a value under a name of its own.
  operators = listToAttrs (map
    (variant: let
      inherit (form variant) payload finish like;
      params = variant."x-params" or [];
      arity = length (payload.prefixItems or [null]);
      listed = xs:
        finish (
          if payload ? prefixItems
          then xs
          else head xs
        );
      arms = variant."x-arms";
      items = variant."x-items";
      named = of: level: "${of.name}/${toString level}";
      # A function inside another names its value the same way, so the
      # functions are called once to find the numbers that are taken.
      free = of: handed: 1 + deepest of.name (values.write (handed 0));
      through = method: {
        inherit method;
        fn = method;
      };
    in {
      name = variant."x-fn";
      value =
        if variant ? "x-arms"
        then
          through
          (self: given: let
            handed = level: mapAttrs (arm: f: f (ref [(named arms level)] (self._shape._arms.${arm} or {}))) given;
            level = free arms handed;
          in
            finish {
              ${arms.of} = self;
              ${arms."as"} = named arms level;
              ${arms.arms} = handed level;
            })
        else if variant ? "x-items"
        then
          through
          (self: f: let
            handed = level: f (ref [(named items level)] (self._shape._item or {}));
            level = free items handed;
            to = handed level;
          in
            like {
              ${items.of} = self;
              ${items."as"} = named items level;
              ${items.to} = to;
            } {
              _shape =
                if items.keeps or false
                then self._shape or {}
                else {_item = shapeOf to;};
            })
        # A value made of fields has the shape they declare, as `fromJson`
        # has that of its type.
        else if payload ? properties
        then {fn = curry (length params) (xs: extendable (held: like held {_shape = view {} payload held;}) asGiven (zip params xs));}
        else {
          fn = curry arity listed;
          # `a.eq b` is `eq a b`. With `x-choices`, `a.is.b` is `is a "b"`.
          method = self:
            if variant ? "x-choices"
            then
              listToAttrs (map (choice: {
                name = choice;
                value = listed [self choice];
              }) (self._shape._values or []))
            else curry (arity - 1) (xs: listed ([self] ++ xs));
        };
    })
    (filter (v: v ? "x-fn") variants));

  methods = self: mapAttrs (_: o: o.method self) (keep (o: o ? method) operators);

  # A function is called once per system, with the name of the system and
  # what the project's `args` give for it.
  forEachSystem = scope: v:
    mapAttrs (system: host:
      if isFunction v
      then call v (host // {inherit system;})
      else v)
    scope.${values.host};

  made' = s: concatMap (u: kinds (open u)) (s."x-make" or []);
  makers = s: foldl' (all: variant: all // maker variant) {} (made' s);
  maker = variant: let
    inherit (form variant) finish;
    params = variant."x-params" or [];
  in
    if variant ? "x-fn"
    then {${variant."x-fn"} = operators.${variant."x-fn"}.fn;}
    else if variant ? "x-each" || fixed variant == {}
    then {}
    else {${head (attrValues (fixed variant))} = curry (length params) (xs: extendable finish asGiven (zip params xs));};

  # `define f` makes a call of `f` take the `x-reserved` fields next to its
  # arguments. They are laid over what `f` returns, or over each step of a
  # group. A field `f` sets itself is refused, so that neither is lost.
  reserved = s: concatMap (variant: attrNames (keep (p: p."x-reserved" or false) (variant.properties or {}))) (made' s);
  define = s: let
    names = reserved s;
    tags = concatMap (variant: attrNames (fixed variant)) (made' s);
  in
    f: args: let
      given = intersectAttrs (set names (_: null)) args;
      twice = v: attrNames (intersectAttrs given v);
      lay = v:
        if written v && !(builtins.any (tag: v ? ${tag}) tags)
        then mapAttrs (_: lay) v
        else if isAttrs v && twice v != []
        then throw "brawl: a function made with `define` sets `${head (twice v)}`, and so does the call of it"
        # Calling the result again for more fields keeps the ones laid on here.
        else
          v
          // given
          // (
            if v ? __functor
            then {__functor = _: more: lay (v more);}
            else {}
          );
    in
      lay (f (removeAttrs args names));

  # The value made for an entry the schema marks `x-each`, as
  # `secrets.github` is. Called, the fields that are not its own go under
  # `rest`, as in `secrets.github { contents = "read"; }`. `choose` gives it
  # a field for each value, as in `secrets.deploy.env`.
  handle = variant: preset: let
    inherit (form variant) props finish;
    inherit (variant."x-each") rest;
    choose = variant."x-each".choose or null;
    own = removeAttrs props ([rest] ++ attrNames preset ++ attrNames (fixed variant));
    place = have: more: let
      other = removeAttrs more (attrNames own);
    in
      intersectAttrs own more
      // (
        if other == {}
        then {}
        else {${rest} = (have.${rest} or {}) // other;}
      );
  in
    extendable finish place preset
    // (
      if choose == null
      then {}
      else set (choices (open props.${choose})) (value: finish (preset // {${choose} = value;}))
    );

  # `{ "a.b" = x; }` as `{ a.b = x; }`.
  nest = sep: flat: let
    # The separator is one character, and is read as itself in brackets.
    path = name: filter isString (builtins.split "[${sep}]" name);
    under = names: x:
      if names == []
      then x
      else {${head names} = under (tail names) x;};
  in
    if sep == null
    then flat
    else foldl' (all: name: merge all (under (path name) flat.${name})) {} (attrNames flat);

  # The reverse. A group is a set without the field that says the kind of
  # an entry.
  ungroup = s: prefix: v: let
    tags = concatMap (kind: attrNames (fixed kind)) (kinds (open (entry s "")));
    grouped = x: written x && tags != [] && !(builtins.any (tag: x ? ${tag}) tags);
  in
    foldl'
    (all: name:
      all
      // (
        if grouped v.${name}
        then ungroup s (prefix + name + s."x-groups") v.${name}
        else {${prefix + name} = v.${name};}
      ))
    {}
    (attrNames (values.fields v));

  # -------------------------------------------------------------- stand-ins

  # What a function is handed for an argument: a reference, or what the
  # schema lists with `x-make`, `x-define` and `x-make-each`.
  given = scope: at: s0: let
    s = open s0;
    entries = paths:
      concatMap (m:
        if written m.value
        then [m]
        else []) (concatMap (locate scope) paths);
    family = variant: let
      inherit (variant."x-each") name;
    in
      foldl'
      (all: m: merge (nest ((open m.schema)."x-groups" or null) (mapAttrs (n: _: handle variant {${name} = n;}) (values.fields m.value))) all)
      {}
      (entries variant."x-each"."in");
    families =
      foldl' (all: variant: merge all (family variant)) {}
      (filter (v: (v."x-each" or {}) ? "in") (concatMap (u: kinds (open u)) (s."x-make-each" or [])));
  in
    if at != [] && !(s ? "x-make" || s ? "x-make-each")
    then ref at (shape scope s)
    else
      makers s
      // (
        if s ? "x-define"
        then {${s."x-define"} = define s;}
        else {}
      )
      // families
      // mapAttrs (k: given scope (at ++ [k])) (s.properties or {});

  # The fields a reference has. `x-declared` names the part of the rules
  # that declares them. `_each` holds one union for each step that is followed.
  shape = scope: s0: let
    s = open s0;
    parts = locate scope s."x-declared";
    part = head parts;
    found =
      if parts == []
      then {}
      else view scope part.schema part.value;
    arms = choices (open s."x-union");
    union = of: {
      _values = arms;
      _arms = set arms (_: of);
    };
  in
    if choices s != null
    then {_values = choices s;}
    else if !(s ? "x-declared")
    then mapAttrs (_: shape scope) (s.properties or {})
    else if s ? "x-item"
    then found._item or {}
    else if s ? "x-union"
    then
      (
        if several scope s
        then {_each = mapAttrs (_: union) found;}
        else union found
      )
    else found;

  # True if the part a union is made of is several by name.
  several = scope: s: let
    parts = locate scope s."x-declared";
  in
    s ? "x-union" && parts != [] && written (head parts).value;

  # The parts of the rules a path names. It starts at an `x-scope` object
  # or at `self`, and `*` is every entry of a map.
  locate = scope: path:
    foldl'
    (parts: name:
      concatMap
      (part:
        if name != "*"
        then [
          {
            schema = entry (open part.schema) name;
            value = part.value.${name} or null;
          }
        ]
        else if !written part.value
        then []
        else
          map (n: {
            schema = entry (open part.schema) n;
            value = part.value.${n};
          }) (attrNames (values.fields part.value)))
      parts)
    (
      if scope ? ${head path}
      then [scope.${head path}]
      else []
    )
    (tail path);

  # A value that can be called is laid over whole.
  merge = a: b: let
    whole = x: !isAttrs x || x ? __functor;
  in
    if whole a || whole b
    then b
    else
      a
      // mapAttrs (n: x:
        if a ? ${n}
        then merge a.${n} x
        else x)
      b;

  # The fields a reference to a part of the rules has, by the `x-view` of
  # each field and the `x-fields` of its kind.
  view = scope: s0: v: let
    s = open s0;
    of = kindOf s v;
    props = of.properties or {};
    shown = name: let
      p = props.${name};
      how = p."x-view";
      inner = v.${name} or null;
    in
      if inner == null
      then {}
      else if how == "flat"
      then view scope p inner
      else if how == "values"
      then {_values = inner;}
      else if how == "item"
      then {_item = view scope p inner;}
      else if how == "arms"
      then {
        _values = attrNames (values.fields inner);
        _arms = mapAttrs (_: view scope (entry (open p) "")) (values.fields inner);
      }
      # One arm that the field declares, and others that hold nothing.
      else if how ? arm
      then
        view scope p inner
        // {
          _values = how."with" ++ [how.arm];
          _arms = set how."with" (_: {}) // {${how.arm} = view scope p inner;};
        }
      else {};
    always = merge (shape scope (s."x-fields" or {})) (shape scope (of."x-fields" or {}));
    # A misspelt name leaves out the fields its part gives, and a function that reads one
    # would fail in nix. So a part with a name the schema does not know is read as if it had
    # every field, and `brawl plan` names the misspelt one.
    unknown = filter (name: !(props ? ${name})) (attrNames (values.fields v));
    every = listToAttrs (map (name: {
      inherit name;
      value = {};
    }) (attrNames props));
  in
    # A value that is passed on is read the way it was.
    if isAttrs v && v ? _shape
    then v._shape
    else if written v && (of.additionalProperties or true) == false && unknown != []
    then view scope s0 every
    else if props != {} || s ? "x-fields"
    then foldl' merge always (map shown (attrNames (keep (p: p ? "x-view") props)))
    # The items of a list that have the field `x-named` names, by it.
    else if s ? "x-named" && isList v
    then
      listToAttrs (map (item: {
        name = item.${s."x-named"};
        value = view scope s.items item;
      }) (filter (item: isAttrs item && item ? ${s."x-named"}) v))
    else if written v
    then nest (s."x-groups" or null) (mapAttrs (name: view scope (entry s name)) (values.fields v))
    else {};

  # ------------------------------------------------------------------ rules

  # A function that names its arguments is handed only those, so it needs
  # no `...`.
  call = f: args: let
    names = functionArgs f;
  in
    f (
      if names == {}
      then args
      else intersectAttrs names args
    );

  # A set an author wrote, as opposed to a value brawl made or a derivation.
  written = v: isAttrs v && !(v ? _ser) && !(v ? outPath);

  # Calls every function of the rules with references in place of the
  # values a job has, so that the plan holds what each returns.
  walk = scope: s0: v: let
    s = open s0;
    of = kindOf s v;
  in
    if s ? "x-per-system"
    then mapAttrs (_: walk scope (entry s "")) (forEachSystem scope v)
    # The rules of a project come with the systems of the plan, which
    # everything inside them is made with, next to what the `args` they
    # return give for each.
    else if s ? "x-args" && (isFunction v || isAttrs v && v ? ${values.call})
    then let
      returns = removeAttrs s ["x-args"];
      hosts = !isFunction v && v ? ${values.host};
      # Nothing reads the host while the rules are called, so it can be
      # made from what they return.
      raw = call (v.${values.call} or v) (given within [] s."x-args");
      hosted =
        scope
        // (
          if hosts
          then {${values.host} = v.${values.host} (raw.args or (_: {}));}
          else {}
        );
      within =
        hosted
        // {
          self = {
            schema = returns;
            value = result;
          };
        };
      result = walk within returns (
        if hosts
        then removeAttrs raw ["args"]
        else raw
      );
    in
      result
    # A function inside another of the same name is handed `<name>/<depth>`,
    # so that each reference says which of the two it reads.
    else if s ? "x-arg" && isFunction v
    then let
      name = head (attrNames s."x-arg");
      depth = scope.${values.depth}.${name} or 0;
      bound =
        if depth == 0
        then name
        else "${name}/${toString depth}";
      within = scope // {${values.depth} = (scope.${values.depth} or {}) // {${name} = depth + 1;};};
      arg = open s."x-arg".${name};
      has = shape scope arg;
    in
      # Nothing reads `has` before the call, since the steps a function
      # returns can be what it is handed.
      walk within (removeAttrs s ["x-arg"])
      (
        if several scope arg
        then call v (mapAttrs (k: ref [bound k]) has._each)
        else v (ref [bound] has)
      )
    else if written v
    then let
      # A part that names its systems, as a step can, is made for those.
      hosted =
        if of ? "x-systems" && v ? ${of."x-systems"}
        then scope // {${values.host} = intersectAttrs (set v.${of."x-systems"} (_: null)) scope.${values.host};}
        else scope;
      here =
        if of ? "x-scope"
        then
          hosted
          // {
            ${of."x-scope"} = {
              schema = of;
              value = walked;
            };
          }
        else hosted;
      entries =
        if of ? "x-groups"
        then ungroup of "" v
        else values.fields v;
      walked = fixed of // mapAttrs (k: walk here (entry of k)) entries // {${values.from} = v;};
    in
      walked
    else if isList v && s ? items
    then map (walk scope s.items) v
    else v;
in
  {
    systems,
    projects,
    args ? _: {},
  }: let
    rules = f: {
      ${values.host} = own: set systems (system: call args {inherit system;} // call own {inherit system;});
      ${values.call} = kit: call f (kit // {inherit systems;});
    };

    plan = walk {} schema (own schema {projects = mapAttrs (_: rules) projects;});
    placed = values.sources [] plan;
  in
    values.write plan
    // own schema {
      sources = listToAttrs (map (found: found // {value = removeAttrs found.value ["path"];}) placed);
      # A flake's files may only exist inside evaluation, so the text of each is written out.
      files = listToAttrs (map (found: {
          name = found.value.file;
          value = builtins.readFile found.value.path;
        })
        placed);
      systems = builtins.sort builtins.lessThan systems;
    }
