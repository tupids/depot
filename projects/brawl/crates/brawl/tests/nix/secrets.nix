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
        vault = "k";
      };
      app = {
        kind = "githubApp";
        vault = "a";
      };
      role = {
        kind = "awsRole";
        vault = "r";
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
  # A secret is used by any project of the repository, whichever declares it.
  fromAnotherProject =
    (repo {
      a = {secret, ...}: {secrets.key = secret.raw "k";};
      b = {step, ...}: {
        jobs.j = {
          on.push = {};
          steps = {secrets}: {
            s = step {
              run = "sh";
              env.T = secrets.key;
            };
          };
        };
      };
    }).projects.b.jobs.j.steps.s.env
    == {T."$secret".name = "key";};
}
