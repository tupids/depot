# Turns the job definitions into a plan: plain data, no functions.
#
# `brawl` is the module the shipped actions take their scripts from. `root`
# and each of `projects` is `{ module, rules }`, where `rules` is a project
# file or the function in one.
#
# Nothing here runs a step. Inputs, `rev` and step outputs are stand-ins that
# record where a value will come from; Nix cannot compute with them, so a
# condition or a string can only ever carry one, never depend on its value.
{ brawl, root, projects }:
let
  inherit (builtins)
    mapAttrs attrNames isAttrs isList isFunction isString isPath toJSON fromJSON hashString
    substring replaceStrings filter head listToAttrs functionArgs removeAttrs
    length concatStringsSep unsafeDiscardStringContext;

  inherit ((import ./types.nix { }).brawl) types mark;
  events = (import ./events.nix { }).brawl.events { inherit types; };

  filterAttrs = f: set:
    listToAttrs (map (n: { name = n; value = set.${n}; })
      (filter (n: f set.${n}) (attrNames set)));

  # ---------------------------------------------------------------- values

  # Anything special carries `_ser`: what it looks like in the plan.
  ser = v:
    if isAttrs v then
      if v ? _ser then v._ser
      else if v ? check && v ? options then serType v
      else if v.type or null == "derivation" then {
        build = unsafeDiscardStringContext v.drvPath;
        inherit (v) name;
      }
      else mapAttrs (_: ser) v
    else if isList v then map ser v
    else if isFunction v then throw "a function cannot appear in a plan"
    else if isString v then serString v
    else if isPath v then serString "${v}"
    else v;

  # A string with lazy values in it becomes its parts, in order:
  #   "Release sdk ${inputs.version}"
  #   → { concat = [ "Release sdk " { ref = "inputs.version"; } ]; }
  #
  # A string that names store paths keeps what has to be built for them to
  # exist, since the plan is read where nothing has been built:
  #   "${module.checks.tests}/coverage/lcov.info"
  #   → { text = "/nix/store/…-tests/coverage/lcov.info"; builds = [ "/nix/store/…-tests.drv" ]; }
  serString = s:
    let
      builds = attrNames (builtins.getContext s);
      parts = map (p: if isList p then { ref = head p; } else p)
        (filter (p: p != "") (builtins.split "${mark}([^${mark}]+)${mark}" (unsafeDiscardStringContext s)));
      text =
        if !(builtins.any isAttrs parts) then unsafeDiscardStringContext s
        else if length parts == 1 then head parts
        else { concat = parts; };
    in
    if builds == [ ] then text else { inherit text builds; };

  serType = t: { type = t.name; } // ser t.options;

  mkCond = c: {
    _lazy = true;
    _ser = { cond = c; };
    not = mkCond { not = c; };
  };

  # A value known only when the job runs. Interpolating it into a string
  # leaves its path between two marks, which `serString` splits back out.
  mkRef = path: type:
    let
      me = { ref = path; };
      cmp = op: n: mkCond { ${op} = [ me (ser n) ]; };
      values = if type == null then [ ] else type.options.values or [ ];
    in
    {
      _lazy = true;
      _type = type;
      _ser = me;
      __toString = _: "${mark}${path}${mark}";
      eq = cmp "eq";
      gt = cmp "gt";
      gte = cmp "gte";
      lt = cmp "lt";
      lte = cmp "lte";
      matches = cmp "matches";
      not = mkCond { not = me; };
      is = listToAttrs (map (v: { name = v; value = mkCond { is = [ me v ]; }; }) values);
    };

  # No `__toString`: a secret cannot be put in a string.
  mkSecretRef = path: {
    _lazy = true;
    _ser = { ref = path; secret = true; };
  };

  serWhen = c: if isList c then { all = map ser c; } else ser c;

  lifecycle = a:
    (if a ? when then { when = serWhen a.when; } else { })
    // (if a ? create then { create = serWhen a.create; } else { });

  # ----------------------------------------------------------------- steps

  # A step does not know the name it is bound to, so its outputs refer to a
  # hash of its own contents. `nameSteps` swaps the hashes for the names.
  mkStep = { node, outputs ? { }, secretOutputs ? { }, events ? { }, extra ? (_: { }) }:
    let
      id = "@" + substring 0 16 (hashString "sha256" (toJSON node));
      p = "steps.${id}";
      view = k: mkCond { ${k} = id; } // {
        log.url = mkRef "${p}.on.${k}.log.url" types.string;
        outcome = mkRef "${p}.on.${k}.outcome" types.string;
      };
    in
    mapAttrs (n: t: mkRef "${p}.${n}" t) outputs
    // mapAttrs (n: _: mkSecretRef "${p}.${n}") secretOutputs
    // {
      _node = node;
      _id = id;
      _lazy = true;
      _ser = { step = id; };
      on = {
        failed = view "failed";
        success = view "success";
        always = view "always";
        expired = mkCond { expired = id; };
      } // mapAttrs
        (e: spec: mkCond { event = [ id e ]; }
        // mapAttrs (o: t: mkRef "${p}.on.${e}.${o}" t) (spec.outputs or { }))
        events;
    }
    // extra id;

  nameSteps = steps:
    let
      s = filterAttrs (v: isAttrs v && v ? _node) steps;
      names = attrNames s;
      ids = map (n: s.${n}._id) names;
      same = filter (n: length (filter (i: i == s.${n}._id) ids) > 1) names;
      apply = v: fromJSON (replaceStrings ids names (toJSON v));
    in
    if same == [ ] then { inherit apply; steps = apply (mapAttrs (_: v: v._node) s); }
    else throw "steps ${concatStringsSep ", " same} are identical";

  # A step that is used but not bound in `steps` has no name, so its id is
  # still in the plan and the step itself is in none of them.
  bound = what: v:
    if length (builtins.split "@[0-9a-f]{16}" (toJSON v)) == 1 then v
    else throw "${what}: a step is used without being bound in `steps`";

  # What a trigger or a `start` gives a job must be inputs the job declares,
  # with values of the declared type.
  checkMapping = what: declared: m:
    mapAttrs
      (n: v:
        let
          t = declared.${n} or (throw "${what}: `${n}` is not an input of this job");
          from = if isAttrs v && v ? _type && v._type != null then v._type.name else null;
        in
        if from != null && from != t.name then throw "${what}: input `${n}` is ${t.name}, but is given ${from}"
        else if t.check v then v
        else throw "${what}: input `${n}` is not a ${t.name}")
      m;

  # --------------------------------------------------------------- actions

  fillArgs = what: decl: given:
    let unknown = filter (n: !(decl ? ${n})) (attrNames given);
    in
    if unknown != [ ] then throw "${what}: unknown argument `${head unknown}`"
    else
      mapAttrs
        (n: t:
          let
            v =
              if given ? ${n} then given.${n}
              else if t.options ? default then t.options.default
              else if t.name == "optional" then null
              else throw "${what}: missing argument `${n}`";
          in
          if t.check v then v else throw "${what}: argument `${n}` is not a ${t.name}")
        decl;

  # The definition says which slots exist and what is safe for each; the
  # step says which secret fills each slot.
  bindSecrets = what: def: given: secrets:
    let
      tagged = mapAttrs (n: t: t // { _arg = n; }) (def.args or { });
      decl = if def ? secretArgs then def.secretArgs { args = tagged; } else { };
      values = if given ? secretArgs then given.secretArgs secrets else { };
      extra = filter (n: !(decl ? ${n})) (attrNames values);
      safe = d: map (a: a._arg) (d.safe or [ ]);
    in
    if extra != [ ] then throw "${what}: no secret slot `${head extra}`"
    else {
      inherit values;
      plan = mapAttrs
        (slot: d:
          if values ? ${slot} then ser values.${slot} // { safe = safe d; }
          else throw "${what}: secret `${slot}` was not supplied")
        decl;
    };

  callArgs = given: removeAttrs given [ "when" "create" "secretArgs" ];

  bindResource = secrets: name: def: given:
    let
      args = fillArgs name def.args (callArgs given);
      sec = bindSecrets name def given secrets;
      key = def.key ({ inherit args; }
        // (if functionArgs def.key ? job then { job.id = mkRef "job.id" types.string; } else { }));
      node = {
        kind = "resource";
        action = name;
        args = ser args;
        secretArgs = sec.plan;
        key = ser key;
        scripts = ser ({ inherit (def) up; } // (if def ? down then { inherit (def) down; } else { }));
      }
      // (if def ? idle then { inherit (def) idle; } else { })
      // lifecycle given;
    in
    mkStep {
      inherit node;
      outputs = def.outputs or { };
      events = def.events or { };
      extra = id:
        if (def.ops or { }) ? update then {
          update = u: mkStep {
            node = { kind = "update"; target = id; args = ser (callArgs u); } // lifecycle u;
          };
        } else { };
    };

  # A task is expanded here: its sub-steps appear in the plan with the
  # caller's arguments and secrets already wired in.
  bindTask = secrets: name: def: given:
    let
      args = fillArgs name def.args (callArgs given);
      sec = bindSecrets name def given secrets;
      sub = def.steps { inherit args; secretArgs = sec.values; };
      outs = def.outputs { steps = sub; };
      souts = if def ? secretOutputs then def.secretOutputs { steps = sub; } else { };
      named = nameSteps sub;
      node = {
        kind = "task";
        action = name;
        args = ser args;
        secretArgs = sec.plan;
        steps = named.steps;
        outputs = named.apply (ser outs);
        secretOutputs = named.apply (ser souts);
      } // lifecycle given;
    in
    mkStep {
      inherit node;
      outputs = mapAttrs (_: r: r._type) outs;
      secretOutputs = souts;
    };

  bindActions = secrets: prefix: set:
    mapAttrs
      (n: v:
        if v ? _resource then bindResource secrets (prefix + n) v._resource
        else if v ? _task then bindTask secrets (prefix + n) v._task
        else bindActions secrets (prefix + n + ".") v)
      set;

  # ------------------------------------------------------------------ core

  core = {
    run = a: mkStep {
      node = { kind = "run"; }
        // ser (removeAttrs a [ "when" "outputs" "secretOutputs" ])
        // (if a ? outputs then { outputs = mapAttrs (_: serType) a.outputs; } else { })
        // (if a ? secretOutputs then { secretOutputs = mapAttrs (_: serType) a.secretOutputs; } else { })
        // lifecycle a;
      outputs = a.outputs or { };
      secretOutputs = a.secretOutputs or { };
      extra = id: {
        mounts = mapAttrs (n: _: mkRef "steps.${id}.mounts.${n}" types.path) (a.mounts or { });
      };
    };

    gitClone = a: mkStep {
      node = { kind = "gitClone"; network = true; } // ser a;
      outputs.dir = types.path;
    };

    coverage = a: mkStep {
      node = { kind = "coverage"; } // ser a;
      outputs = { hasChanges = types.bool; markdown = types.string; };
    };

    changed = base: build: mkStep {
      node = { kind = "changed"; base = ser base; build = ser build; };
    };

    approval = a: mkStep {
      node = { kind = "approval"; } // ser (removeAttrs a [ "when" ]) // lifecycle a;
      outputs.status = types.enum { values = [ "approved" "rejected" "expired" ]; };
    };

    start = job: a: mkStep {
      node = {
        kind = "start";
        job = ser job;
        rev = ser a.rev;
        inputs = ser (checkMapping "start" job._inputs a.inputs);
      } // lifecycle a;
    };

    # The same build, evaluated at another commit.
    call = rev: build: { _lazy = true; _ser = ser build // { at = ser rev; }; };

    diff = a: b: { _lazy = true; _ser = { diff = [ (ser a) (ser b) ]; }; };
  };

  # --------------------------------------------------------------- secrets

  secretKinds = listToAttrs (map
    (kind: { name = kind; value = decl: { inherit kind decl; }; })
    [ "forward" "ghApp" "awsRole" ]);

  nameSecret = name: s:
    { _ser = { secret = name; }; }
    // (if s.kind == "ghApp" then {
      __functor = _: scope: { _ser = { secret = name; inherit scope; }; };
    } else { });

  # -------------------------------------------------------------- projects

  actionKinds = {
    inherit types;
    inherit (core) run gitClone;
    resource = def: { _resource = def; };
    task = def: { _task = def; };
  };

  shipped = (import ./actions.nix { module = brawl; }).brawl.actions actionKinds;

  evalProject = rootSecrets: name: { module, rules }:
    let
      b = ((if isFunction rules then rules else import rules) { inherit module; }).brawl;

      declared = if b ? secrets then b.secrets secretKinds else { };
      secrets = mapAttrs nameSecret (rootSecrets // declared);

      own = if b ? actions then b.actions actionKinds else { };
      clash = filter (n: shipped ? ${n}) (attrNames own);
      actions =
        if clash != [ ] then throw "${name}: action `${head clash}` is already defined by brawl"
        else bindActions secrets "" (shipped // own);

      defined = mapAttrs (_: mk: mk (core // { inherit types actions module jobs; })) (b.jobs or { });
      jobs = mapAttrs (n: job: { _ser = { job = "${name}/${n}"; }; _inputs = job.inputs or { }; }) defined;

      evalJob = id: job:
        let
          inputs = mapAttrs (n: t: mkRef "inputs.${n}" t) (job.inputs or { });
          steps = job.steps { inherit inputs; rev = mkRef "rev" types.string; };
          named = nameSteps steps;

          # `{ event }:`, `{ inputs }:` and `{ steps }:` hooks are each called
          # once, here, with stand-ins. What they return is stored as data;
          # the functions themselves are never run again.
          hook = kind: f:
            let
              want = functionArgs f;
              event = mapAttrs (n: t: mkRef "event.${n}" t) events.${kind};
            in
            if want ? event && !(events ? ${kind}) then throw "a `${kind}` trigger has no event"
            else
              f ((if want ? event then { inherit event; } else { })
                // (if want ? inputs then { inherit inputs; } else { })
                // (if want ? steps then { inherit steps; } else { }));

          serTrigger = kind:
            let
              go = name: v:
                if isFunction v then ser ((if name == "inputs" then checkMapping kind (job.inputs or { }) else (x: x)) (hook kind v))
                else if isAttrs v && !(v ? _ser) then mapAttrs go v
                else ser v;
            in
            go kind;
        in
        bound "${name}/${id}" {
          inputs = mapAttrs (_: serType) (job.inputs or { });
          on = named.apply (mapAttrs serTrigger job.on);
          inherit (named) steps;
        };
    in
    {
      inherit declared;
      plan = {
        secrets = mapAttrs (_: s: { inherit (s) kind; } // ser s.decl) declared;
        jobs = mapAttrs evalJob defined;
      } // (if b ? coverage then { coverage = ser (b.coverage { }); } else { });
    };

  top = evalProject { } "root" root;
in
if projects ? root then throw "a project cannot be called `root`"
else { root = top.plan; } // mapAttrs (name: project: (evalProject top.declared name project).plan) projects
