# One step reading another.
{
  stepsOf,
  each,
  ...
}: let
  ref = path: {"$ref" = path;};
in {
  reference =
    (stepsOf ({
      step,
      types,
      steps,
      ...
    }: {
      a = step {
        run = "sh";
        out.o = types.string;
      };
      b = step {
        run = "sh";
        args = [steps.a.o "x ${steps.a.o}"];
      };
      c = step {
        run = "sh";
        args = [steps.a.log];
        when = steps.a.failed;
      };
    }))
    == {
      a = {
        kind = "step";
        run = each "sh";
        out.o.type = "string";
      };
      b = {
        kind = "step";
        run = each "sh";
        args = [(ref ["steps" "a" "o"]) {"$concat" = ["x " (ref ["steps" "a" "o"])];}];
      };
      c = {
        kind = "step";
        run = each "sh";
        args = [(ref ["steps" "a" "log"])];
        when = ref ["steps" "a" "failed"];
      };
    };
  # A function that returns several steps is a group. Its steps are named
  # with the group, and read through it.
  group = let
    migrate = {
      step,
      types,
      ...
    }: {
      apply = step {
        run = "sh";
        out.version = types.string;
      };
    };
    s = stepsOf ({
        step,
        steps,
        ...
      } @ kit: {
        migration = migrate kit;
        after = step {
          run = "sh";
          args = [steps.migration.apply.version];
        };
      });
  in
    builtins.attrNames s == ["after" "migration.apply"] && s.after.args == [(ref ["steps" "migration" "apply" "version"])];
  # The steps brawl has itself say what they return.
  builtIn =
    (stepsOf ({
      step,
      changed,
      coverage,
      approval,
      event,
      steps,
      ...
    }: {
      t = changed {
        since = event.base;
        of = "src";
      };
      c = coverage {against = event.base;};
      s = approval {
        from = ["team:admins"];
        message = steps.c.markdown;
      };
      r = step {
        run = "sh";
        args = [steps.s.by];
        when = [steps.t.changed steps.c.hasChanges steps.s.approved];
      };
    })).r
    == {
      kind = "step";
      run = each "sh";
      args = [(ref ["steps" "s" "by"])];
      when = [(ref ["steps" "t" "changed"]) (ref ["steps" "c" "hasChanges"]) (ref ["steps" "s" "approved"])];
    };
  # A resource declares the outputs its `create` and `update` write, and
  # hands them to the steps that come later as `prev`.
  resource = let
    s = stepsOf ({
      step,
      resource,
      types,
      steps,
      ...
    }: {
      r = resource {
        ttl = "72h";
        out.id = types.int;
        create.run = "up";
        update = prev: {
          run = "edit";
          args = [prev.id];
        };
        destroy = prev: {
          run = "down";
          args = [prev.id];
        };
      };
      a = step {
        run = "sh";
        args = [steps.r.id];
      };
    });
  in
    s.r
    == {
      kind = "resource";
      ttl = "72h";
      out.id.type = "int";
      create.run = each "up";
      update = {
        run = each "edit";
        args = [(ref ["prev" "id"])];
      };
      destroy = {
        run = each "down";
        args = [(ref ["prev" "id"])];
      };
    }
    && s.a.args == [(ref ["steps" "r" "id"])];
  # The commands of a `together` are a list. One with an `id` is read as
  # `self.<id>`, and the steps outside read what `out` names.
  together = let
    s = stepsOf ({
      step,
      together,
      types,
      steps,
      ...
    }: {
      t = together {
        commands = self: [
          {run = "git";}
          {
            id = "edit";
            run = "sh";
            out.commit = types.string;
          }
          {
            always = true;
            run = "sh";
            args = [self.edit.commit];
          }
        ];
        out = self: {inherit (self.edit) commit;};
      };
      a = step {
        run = "sh";
        args = [steps.t.commit];
      };
    });
  in
    s.t.commands
    == [
      {run = each "git";}
      {
        id = "edit";
        run = each "sh";
        out.commit.type = "string";
      }
      {
        always = true;
        run = each "sh";
        args = [(ref ["self" "edit" "commit"])];
      }
    ]
    && s.t.out == {commit = ref ["self" "edit" "commit"];}
    && s.a.args == [(ref ["steps" "t" "commit"])];
}
