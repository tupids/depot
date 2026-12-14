# Jobs and triggers

A job is a trigger and the steps it starts:

```nix
jobs.deploy = {
  on.push.branches = [ "main" ];
  lock = "deploy-billing";

  steps = { event, steps, secrets }: {
    apply = step {
      run = { scripts }: lib.getExe scripts.deploy;
      args = [ event.sha ];
    };
  };
};
```

`steps` is handed `event`, what started the job, the job's own `steps`, and the project's
[`secrets`](secrets.md). Two jobs with the same `lock` never run at once.

## Triggers

A job has exactly one trigger. Every event has `repo` and `sha`, plus the fields of its trigger.

| Trigger               | Starts the job on                     | `event` adds                                   |
| --------------------- | ------------------------------------- | ---------------------------------------------- |
| `on.pullRequest.into` | A pull request into a matching branch | `number`, `base`, `head`, `state`              |
| `on.push.branches`    | A push to a matching branch           | `branch`, `before`, the commit before the push |
| `on.tag.names`        | A matching tag                        | `tag`                                          |
| `on.schedule.cron`    | A cron schedule                       | nothing                                        |
| `on.dispatch.fields`  | A person in the panel                 | each field by name                             |

Names are regular expressions the whole name has to match. Without any, every name matches.

### Pull requests

Everything that happens on a pull request, such as a push, a comment or a review request, updates
the same `event`. Steps only rerun when a field they read changes.

`sha` is the merge commit. `state` is `draft`, `open`, `closed` or `merged`, so a job tears down
what it made by testing it:

```nix
site = resource {
  when = event.state.is.open;
  create.run = { scripts }: lib.getExe scripts.site-up;
  destroy = prev: { run = { scripts }: lib.getExe scripts.site-down; };
};
```

`require` holds the merge until each of its conditions holds. `bypass` lists who can merge anyway:

```nix
jobs.check = {
  on.pullRequest.into = [ "main" ];
  steps = { ... }: { /* … */ };
  require = { steps }: [ (any [ steps.touched.changed.not (steps.plan.destroys.eq 0) ]) ];
  bypass = [ "team:admins" ];
};
```

### Dispatch

A dispatch job is started by hand. Each field is a [type](values.md), or a type with how to show it:

```nix
on.dispatch.fields = {
  reason = types.string;
  version = {
    type = types.string;
    pattern = "[0-9]+\\.[0-9]+\\.[0-9]+";
    default = "1.0.0";
    help = "The release to roll back to";
    placeholder = "1.0.0";
  };
};
```

`pattern` is a regular expression the whole text has to match. Steps read the field as
`event.version`.
