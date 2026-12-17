# The helpers the monorepo's brawl rules call, and the secrets of the repository's vault every
# project declares. Each helper expands into the steps of the job that calls it, and none names a
# secret: the job hands it one.
{
  step,
  resource,
  define,
  types,
  toJson,
  data,
  secret,
  vaults,
  pkgsOf,
  ...
}: let
  # A stand-in for a script that is not written yet. It lets the rules that call a helper
  # evaluate, and fails when it is run.
  script = name: {system}:
    (pkgsOf system).writeShellScriptBin name ''
      echo "${name} is not written yet" >&2
      exit 1
    '';
in {
  # The key is made up.
  repoSecrets.ghToken = secret.githubApp {
    vault = vaults.repo;
    key = "github-app";
  };

  github = {
    # One comment on a pull request, which is edited when `body` changes.
    comment = define ({
      repo,
      pr,
      body,
      token,
    }:
      resource {
        out = {
          id = types.int;
          url = types.string;
        };

        create = {
          run = script "gh-comment-up";
          # `body` is written as text, so a body that is missing is an empty
          # argument and the ones after it keep their place.
          args = [repo pr "${body}"];
          env.GH_TOKEN = token;
          network = true;
        };

        update = prev: {
          run = script "gh-comment-up";
          args = [repo pr "${body}" prev.id];
          env.GH_TOKEN = token;
          network = true;
        };

        destroy = prev: {
          run = script "gh-comment-delete";
          args = [repo prev.id];
          env.GH_TOKEN = token;
          network = true;
        };
      });

    # A branch with the commit `patch` describes, and the pull request for it.
    pullRequest = define ({
      repo,
      base,
      branch,
      title,
      body,
      patch,
      token,
      recreate ? false,
    }:
      resource {
        out = {
          number = types.int;
          url = types.string;
        };

        create = {
          run = script "gh-pr-up";
          args = [repo base branch title "${body}" patch recreate];
          env.GH_TOKEN = token;
          network = true;
        };

        # A branch that is started over is a new pull request, with a number
        # of its own.
        update = prev: {
          run = script "gh-pr-up";
          args = [repo base branch title "${body}" patch recreate prev.number];
          env.GH_TOKEN = token;
          network = true;
        };

        destroy = prev: {
          run = script "gh-pr-close";
          args = [repo prev.number];
          env.GH_TOKEN = token;
          network = true;
        };
      });

    # A published release is never removed, so there is no `destroy`.
    # `artifacts` is the files of the release by name.
    release = define ({
      repo,
      tag,
      artifacts,
      token,
    }:
      resource {
        out.url = types.string;
        create = {
          run = script "gh-release-up";
          # The files are uploaded and never run, so a new build of them needs no new approval.
          args = [repo tag (toJson (builtins.mapAttrs (_: data) artifacts))];
          env.GH_TOKEN = token;
          network = true;
        };
      });
  };

  terraform = {
    # `credentials` is the `env` of a role, as in `secrets.readOnly.env`.
    plan = define ({
      stack,
      credentials,
    }:
      step {
        run = script "terraform-plan";
        args = [stack];
        env = credentials;
        network = true;
        out = {
          hasChanges = types.bool;
          adds = types.int;
          changes = types.int;
          destroys = types.int;
          summary = types.string;
        };
        # The plan file has values of the state in it.
        secretOut.file = types.path;
      });

    # `plan` is the `file` of a `terraform.plan` step.
    apply = define ({
      stack,
      plan,
      credentials,
    }:
      step {
        run = script "terraform-apply";
        args = [stack plan];
        env = credentials;
        network = true;
      });
  };
}
