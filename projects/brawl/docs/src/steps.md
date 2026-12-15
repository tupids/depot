# Steps

A step reads another as `steps.<name>.<output>`, and runs once every step it reads has succeeded.
Every step also has:

| Field     | Holds                                                            |
| --------- | ---------------------------------------------------------------- |
| `failed`  | True for a step that ran and failed                              |
| `blocked` | True for a step that could not run, because one it reads did not |
| `settled` | True once the step has ended, however it did                     |
| `log`     | A link to the log of the step                                    |

## Conditions

`when` is the condition a step runs under. A list holds when each of its parts does:

```nix
alert = step {
  when = any [ steps.apply.failed steps.apply.blocked ];
  run = { scripts }: lib.getExe scripts.notify;
  args = [ "Deploy failed: ${steps.apply.log}" ];
};
```

A step that runs on another's failure reads only what that one has then, so `brawl plan` refuses
`steps.apply.out` under `when = steps.apply.failed`.

A `step`, `resource` or `together` also takes:

- `rerun = true;` runs it even when neither its definition nor what it reads changed since the last
  run of the same job and key ([Goals](goals.md#pure-steps)).
- `cancellable = true;` lets a newer event of the same key stop it while it runs.

## `step`

Runs one program in a sandbox, in an empty folder of its own.

```nix
health = step {
  run = { pkgs }: lib.getExe (pkgs.writeShellApplication {
    name = "health";
    runtimeInputs = [ pkgs.curl ];
    text = ''
      status=$(curl -s -o /dev/null -w '%{http_code}' "$1")
      echo "{ \"status\": $status }" > "$BRAWL_OUTPUT"
    '';
  });
  args = [ "https://example.com" ];
  network = true;
  out.status = types.int;
};
```

- `run` is the program, for each system. `systems` limits the step to some
  ([Platforms](systems.md)).
- `args` and `env` are what it is started with. An argument is text, a number or a bool, so a list
  or record is passed with `.toJson`.
- `network = true;` lets it reach the network. It is written out as `true` or `false`, so the plan
  and every approval say whether a step has it.
- `out` declares the outputs, which the program writes as JSON to `$BRAWL_OUTPUT`. `secretOut` is
  the same for `$BRAWL_SECRET_OUTPUT`, and is never shown. A `path` output is a file handed to each
  step that reads it.

## `resource`

Something that outlives the run that made it, such as a comment or a preview site. `create`,
`update` and `destroy` are commands: plain sets with `run`, `args`, `env`, `network` and `when`. The
last outputs written are handed to `update` and `destroy` as `prev`:

```nix
site = resource {
  when = steps.touched.changed;
  ttl = "72h";
  out = {
    id = types.string;
    url = types.string;
  };
  create = {
    run = { scripts }: lib.getExe scripts.site-up;
  };
  update = prev: {
    run = { scripts }: lib.getExe scripts.site-update;
    args = [ prev.id ];
  };
  destroy = prev: {
    run = { scripts }: lib.getExe scripts.site-down;
    args = [ prev.id ];
  };
};
```

A change calls `update`, which may replace the resource and write the new one's outputs. Without
`update`, a change is `destroy` then `create`. The resource is destroyed once `when` is false, or
`ttl` after it was last applied.

## `together`

Commands that run in order on one machine, in a folder they share. A command is a plain set, as in a
`resource`, plus:

- `id`, so later commands read it as `self.<id>`.
- `out` and `secretOut`, as on a `step`.
- `always = true;`, to run even after an earlier command failed, as long as none it reads did.

The step's own `out` is what other steps read:

```nix
rollout = together {
  commands = self: [
    {
      run = { pkgs }: lib.getExe pkgs.gh;
      args = [ "repo" "clone" "acme/deploy-config" "." ];
      env.GH_TOKEN = secrets.github { contents = "read"; };
      network = true;
    }
    {
      id = "edit";
      run = { scripts }: lib.getExe scripts.set-image;
      out.changed = types.bool;
    }
    {
      id = "push";
      when = self.edit.changed;
      run = { scripts }: lib.getExe scripts.push;
      out.commit = types.string;
    }
  ];
  out = self: { inherit (self.push) commit; };
};
```

A failed command stops the rest and fails the step. A skipped command skips only the commands that
read it, and an output that reads one is optional. Here `commit` is a string or nothing.

## `changed`

True if a build differs from the same build at another commit:

```nix
touched = changed { since = event.base; of = website; };
```

## `coverage`

Compares the [coverage](coverage.md) of the commit with another's. It has `hasChanges` and
`markdown`:

```nix
report = coverage { against = event.base; };
```

## `approval`

Waits for a person to approve in the panel. A rejection or a `timeout` fails it. Once approved it
has `approved` and `by`:

```nix
signoff = approval {
  from = [ "team:release" ];
  message = "Apply ${steps.plan.changes} changes?";
  timeout = "24h";
};
```

## `each`

A step for each element of a list, with its `key`, the keys it waits for under `after`, and its step
under `do`:

```nix
releases = each steps.crates.list (crate: {
  key = crate.name;
  after = crate.deps;
  do = step {
    run = { pkgs }: lib.getExe pkgs.cargo;
    args = [ "publish" "--package" crate.name ];
  };
});
```

`results` has a record for each element, with `key`, `state`, `out` and `log`.

## `follow`

A resource worked out again for each state another step passes through: `pending`, `running`,
`success`, `failed`, `skipped`, `blocked` or `expired`. It is updated only when the result differs:

```nix
notice = follow steps.site (site: resource {
  create = {
    run = { scripts }: lib.getExe scripts.notify;
    args = [
      (site.match {
        pending = _: "Preview queued";
        running = run: "Deploying: ${run.log}";
        success = out: "Preview: ${out.url}";
        failed = fail: "Preview failed: ${fail.log}";
      })
    ];
    network = true;
  };
});
```

`follow { inherit (steps) web api; } ({ web, api }: …)` follows several steps at once.

## Helpers

A helper is a plain nix function that returns a step, or a set of steps. A set is a group, read as
`steps.<group>.<name>`:

```nix
migrate = { databaseUrl }: {
  apply = step {
    run = { scripts }: lib.getExe scripts.migrate;
    env.DATABASE_URL = databaseUrl;
    out.version = types.string;
  };
};

steps = { steps, secrets, ... }: {
  migration = migrate { databaseUrl = secrets.database; };
  plan = step {
    run = { scripts }: lib.getExe scripts.plan;
    args = [ steps.migration.apply.version ];
  };
};
```

A step written without its function, as in `a.when = steps.b.failed;`, is taken for a group, and nix
reports `infinite recursion encountered`.

### `define`

A function wrapped in `define` also takes `when`, `rerun` and `cancellable`, and sets them on what
it returns:

```nix
notify = define ({ text, webhook }: step {
  run = { scripts }: lib.getExe scripts.notify;
  args = [ text ];
  env.WEBHOOK = webhook;
  network = true;
});

alert = notify {
  when = steps.apply.failed;
  text = "Deploy of ${event.sha} failed";
  webhook = secrets.chat;
};
```

### In their own file

No helpers ship with the CLI, so a plan does not change when it is updated. A repository writes its
own. A rules function with no pattern, as in `kit:`, is handed everything to pass on:

```nix
# ci/github.nix
{ define, resource, types, lib, ... }: {
  comment = define ({ repo, pr, body, token }: resource {
    out.id = types.int;
    create = {
      run = { scripts }: lib.getExe scripts.gh-comment;
      args = [ repo pr "${body}" ];
      env.GH_TOKEN = token;
      network = true;
    };
    update = prev: {
      run = { scripts }: lib.getExe scripts.gh-comment;
      args = [ repo pr "${body}" prev.id ];
      env.GH_TOKEN = token;
      network = true;
    };
  });
}
```

```nix
projects.default = kit: let
  github = import ./ci/github.nix (kit // { inherit lib; });
in {
  secrets.github = kit.secret.githubApp { vault = kit.vaults.repo; key = "github-app"; };
  jobs.preview = {
    on.pullRequest = { };
    steps = { event, secrets }: {
      notice = github.comment {
        repo = event.repo;
        pr = event.number;
        body = "Built ${event.head}";
        token = secrets.github { pull_requests = "write"; };
      };
    };
  };
};
```
