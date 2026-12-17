# A secret as a project declares it and as a step is handed it.
{
  repo,
  root,
  job,
  stepsOf,
  each,
  ...
}: let
  envOf = env:
    (stepsOf ({
        step,
        secrets,
        ...
      } @ given: {
        a = step {
          run = "sh";
          env = env given;
        };
      })).a.env;
in {
  declared =
    (root (job (_: {}))).secrets
    == {
      key = {
        kind = "raw";
        key = "k";
      };
      app = {
        kind = "githubApp";
        vault.kind = "repo";
        key = "a";
      };
      role = {
        kind = "awsRole";
        vault = {
          kind = "custom";
          name = "prod";
        };
        key = "r";
      };
    };
  whole = envOf ({secrets, ...}: {T = secrets.key;}) == {T."$secret".name = "key";};
  # A token of an app is asked for with what it may do.
  scope =
    envOf ({secrets, ...}: {T = secrets.app {contents = "write";};})
    == {
      T."$secret" = {
        name = "app";
        scope.contents = "write";
      };
    };
  # A role is handed over as the variables that assume it.
  env =
    envOf ({secrets, ...}: secrets.role.env)
    == {
      "$secret" = {
        name = "role";
        part = "env";
      };
    };
  # A secret in text is a value like any other.
  inText =
    (stepsOf ({
      step,
      secrets,
      ...
    }: {
      a = step {
        run = "sh";
        args = ["Bearer ${secrets.key}"];
      };
    })).a.args
    == [{"$concat" = ["Bearer " {"$secret".name = "key";}];}];
  # A secret a step returns is read like what else it returns. The reader
  # of the plan knows it is one from what the step declares.
  returned =
    (stepsOf ({
      step,
      types,
      steps,
      ...
    }: {
      a = step {
        run = "sh";
        secretOut.file = types.path;
      };
      b = step {
        run = "sh";
        args = [steps.a.file];
      };
    })).b.args
    == [{"$ref" = ["steps" "a" "file"];}];
  # A project is handed only the secrets it declares itself.
  fromAnotherProject =
    (repo {
      a = {secret, ...}: {secrets.key = secret.raw {key = "k";};};
      b = {step, ...}: {
        jobs.j = {
          on.push = {};
          steps = {secrets}: {
            s = step {
              run = "sh";
              args = [
                (
                  if secrets ? key
                  then "seen"
                  else "unseen"
                )
              ];
            };
          };
        };
      };
    }).projects.b.jobs.j.steps.s.args
    == ["unseen"];
  # A vault is written with `vaults`, and the project's own when left out.
  vault =
    (repo {
      a = {
        secret,
        vaults,
        ...
      }: {
        secrets = {
          own = secret.raw {key = "o";};
          shared = secret.raw {
            vault = vaults.custom "prod";
            key = "s";
          };
        };
      };
    }).projects.a.secrets
    == {
      own = {
        kind = "raw";
        key = "o";
      };
      shared = {
        kind = "raw";
        vault = {
          kind = "custom";
          name = "prod";
        };
        key = "s";
      };
    };
}
