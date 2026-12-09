# One entry for each thing the engine promises, true when it holds.
{ plan, hello }:
let
  root = rules: (plan {
    brawl = { };
    root = { module = { }; rules = _: { brawl = rules; }; };
    projects = { };
  }).root;

  ok = rules: (builtins.tryEval (builtins.deepSeq (root rules) true)).success;

  job = steps: { jobs.j = core: { on.dispatch = { }; steps = _: steps core; }; };
  stepsOf = steps: (root (job steps)).jobs.j.steps;

  drv = builtins.unsafeDiscardStringContext hello.drvPath;
  out = builtins.unsafeDiscardStringContext hello.outPath;

  # A resource with one argument and one secret slot.
  thing = {
    secrets = { forward, ... }: {
      key = forward { secret = "k"; owners = [ ]; };
    };
    actions = { resource, types, ... }: {
      thing = resource {
        args.n = types.int;
        secretArgs = { args }: { token = { type = types.string; }; };
        key = { args }: args.n;
        up = "up";
      };
    };
  };
  token.secretArgs = { key, ... }: { token = key; };
  call = args: thing // job ({ actions, ... }: { a = actions.thing args; });

  starts = inputs: {
    jobs = {
      a = { start, jobs, ... }: {
        on.dispatch = { };
        steps = { rev, ... }: { s = start jobs.b { inherit rev inputs; }; };
      };
      b = { types, ... }: {
        inputs.version = types.string;
        on.job = { };
        steps = _: { };
      };
    };
  };
in
{
  derivation = (stepsOf ({ run, ... }: { a = run { run = hello; }; })).a.run
    == { build = drv; inherit (hello) name; };
  storePathInText = (stepsOf ({ run, ... }: { a = run { run = "sh"; args = [ "${hello}/bin/hello" ]; }; })).a.args
    == [{ text = "${out}/bin/hello"; builds = [ drv ]; }];
  file =
    let arg = builtins.head (stepsOf ({ run, ... }: { a = run { run = "sh"; args = [ ./tests.nix ]; }; })).a.args;
    in arg.builds == [ arg.text ];
  dollarBraceIsText = (stepsOf ({ run, ... }: { a = run { run = "sh"; args = [ "\${HOME}" ]; }; })).a.args
    == [ "\${HOME}" ];

  action = ok (call ({ n = 1; } // token));
  unknownArgument = !ok (call ({ n = 1; m = 2; } // token));
  wrongArgument = !ok (call ({ n = "1"; } // token));
  missingSecret = !ok (call { n = 1; });

  boundStep = ok (job ({ run, changed, ... }: rec { c = changed "main" "x"; a = run { run = "sh"; when = c; }; }));
  unboundStep = !ok (job ({ run, changed, ... }: { a = run { run = "sh"; when = changed "main" "x"; }; }));
  identicalSteps = !ok (job ({ run, ... }: { a = run { run = "sh"; }; b = run { run = "sh"; }; }));

  wrongInput = !ok {
    jobs.j = { types, ... }: {
      inputs.pr = types.int;
      on.pullRequest.inputs = { event }: { pr = event.base; };
      steps = _: { };
    };
  };

  start = ok (starts { version = "1"; });
  startUnknownInput = !ok (starts { nope = "1"; });
  startWrongInput = !ok (starts { version = 1; });
}
