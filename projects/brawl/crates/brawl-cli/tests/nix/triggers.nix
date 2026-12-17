# The trigger that starts a job, and the event it hands the steps.
{root, ...}: let
  ref = path: {"$ref" = path;};
  jobOf = j: (root (kit: {jobs.j = j kit;})).jobs.j;
  # The fields of `event` these steps are handed, of the ones every trigger
  # has between them.
  eventOf = on:
    (jobOf (_: {
      inherit on;
      steps = {event}: builtins.filter (name: event ? ${name}) ["repo" "sha" "number" "state" "branch" "tag" "version"];
    })).steps;
in {
  # A trigger says what the event has, and a trigger that is not written
  # says nothing.
  pullRequest = eventOf {pullRequest.into = ["main"];} == ["repo" "sha" "number" "state"];
  push = eventOf {push.branches = ["main"];} == ["repo" "sha" "branch"];
  tag = eventOf {tag.names = ["v.*"];} == ["repo" "sha" "tag"];
  schedule = eventOf {schedule.cron = "0 2 * * *";} == ["repo" "sha"];
  # A misspelt trigger gives the fields of every trigger, so the steps that read one are
  # still made and `brawl plan` can name the misspelt trigger.
  misspelt = eventOf {pullReques2t = {};} == ["repo" "sha" "number" "state" "branch" "tag"];
  # The fields of a dispatch are fields of its event.
  dispatch =
    eventOf {dispatch.fields = {types, ...}: {};}
    == ["repo" "sha"]
    && (jobOf ({
      step,
      types,
      ...
    }: {
      on.dispatch.fields = {
        version = types.string;
        reason = {
          type = types.string;
          help = "For the log";
        };
      };
      steps = {event}: {
        a = step {
          run = "sh";
          args = [event.version event.reason];
        };
      };
    })).steps.a.args
    == [(ref ["event" "version"]) (ref ["event" "reason"])];
  asWritten =
    (jobOf ({types, ...}: {
      on.dispatch.fields = {
        version = types.string;
        count = {
          type = types.int;
          default = 1;
        };
      };
      lock = "deploy";
      steps = _: {};
    }))
    == {
      on.dispatch.fields = {
        version.type = "string";
        count = {
          type.type = "int";
          default = 1;
        };
      };
      lock = "deploy";
      steps = {};
    };
  # The state of a pull request is one of a few values.
  state =
    (jobOf ({step, ...}: {
      on.pullRequest = {};
      steps = {event}: {
        a = step {
          run = "sh";
          when = event.state.is.open;
        };
      };
    })).steps.a.when
    == {"$is" = [(ref ["event" "state"]) "open"];};
  gate =
    (jobOf ({
      step,
      types,
      ...
    }: {
      on.pullRequest = {};
      steps = _: {
        n = step {
          run = "sh";
          out.n = types.int;
        };
      };
      require = {
        event,
        steps,
      }: [(steps.n.n.eq event.number)];
      bypass = ["team:admins"];
    })).require
    == [{"$eq" = [(ref ["steps" "n" "n"]) (ref ["event" "number"])];}];
  # A function is handed what the schema says one in its place is.
  handed = let
    j = jobOf (_: {
      on.pullRequest = {};
      steps = builtins.attrNames;
      require = builtins.attrNames;
    });
  in
    j.steps == ["event" "secrets" "steps"] && j.require == ["event" "steps"];
}
