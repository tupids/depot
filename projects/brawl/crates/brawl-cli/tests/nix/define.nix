# A function an author reuses.
{
  stepsOf,
  each,
  ...
}: let
  ref = path: {"$ref" = path;};
in {
  # A call of a function wrapped in `define` takes `when`, `rerun` and
  # `cancellable` next to the arguments of the function. They are put on
  # what it returns, and the function never sees them.
  define =
    (stepsOf ({
      step,
      define,
      ...
    }: let
      notify = define ({text}:
        step {
          run = "sh";
          args = [text];
        });
    in {
      a = notify {
        text = "x";
        when = true;
        rerun = true;
        cancellable = false;
      };
      b = notify {text = "y";};
    }))
    == {
      a = {
        kind = "step";
        run = each "sh";
        args = ["x"];
        when = true;
        rerun = true;
        cancellable = false;
      };
      b = {
        kind = "step";
        run = each "sh";
        args = ["y"];
      };
    };
  # A function that returns several steps has the fields put on each, and
  # a step can still wait for another one.
  defineGroup =
    (stepsOf ({
      step,
      define,
      steps,
      ...
    }: let
      both = define ({text}: {
        first = step {
          run = "sh";
          args = [text];
        };
        second = step {run = "sh";};
      });
    in {
      a = step {run = "sh";};
      m = both {
        text = "x";
        when = steps.a.failed;
      };
    }))
    == {
      a = {
        kind = "step";
        run = each "sh";
      };
      "m.first" = {
        kind = "step";
        run = each "sh";
        args = ["x"];
        when = ref ["steps" "a" "failed"];
      };
      "m.second" = {
        kind = "step";
        run = each "sh";
        when = ref ["steps" "a" "failed"];
      };
    };
  # A field the function sets itself is not replaced by the call, which
  # is refused.
  defineTwice =
    !(builtins.tryEval (builtins.toJSON (stepsOf ({
      step,
      define,
      ...
    }: let
      gated = define ({text}:
        step {
          run = "sh";
          args = [text];
          when = true;
        });
    in {
      a = gated {
        text = "x";
        when = false;
      };
    })))).success;
  # A call that is called again for more fields keeps the ones it had.
  defineAgain =
    (stepsOf ({
      step,
      define,
      ...
    }: let
      notify = define ({text}:
        step {
          run = "sh";
          args = [text];
        });
    in {
      a = notify {
        text = "x";
        when = true;
      } {network = true;};
    })).a
    == {
      kind = "step";
      run = each "sh";
      args = ["x"];
      when = true;
      network = true;
    };
  # A number with a fraction is written as it is.
  fraction =
    (stepsOf ({
      step,
      parseNumber,
      event,
      ...
    }: {
      a = step {
        run = "sh";
        when = (parseNumber event.head).gt 0.5;
      };
    })).a.when
    == {"$gt" = [{"$parseNumber" = ref ["event" "head"];} 0.5];};
}
