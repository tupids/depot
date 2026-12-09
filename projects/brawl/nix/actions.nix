{ module, ... }:
{
  # The actions brawl ships. Nothing here is special: each is built from the
  # same primitives a project uses, and `module.packages.*` are ordinary
  # scripts in brawl's own repo.
  #
  # An action declares the secrets it needs and never names where they come
  # from; the step that calls it supplies them. For each secret, `safe` lists
  # the arguments whose values its owners do not review: for those, only what
  # was written in the job is approved (the text, which input, which package),
  # not what it evaluates to. Every other argument is approved by value.
  brawl.actions = { task, run, resource, gitClone, types, ... }: {

    # Check out a tree, run a script over it, return the diff.
    # The clone has network and the token; the script never sees the token
    # and only has network if the caller asks. The script itself is reviewed.
    patch = task {
      args = {
        checkout = types.record {
          rev = types.string;
          workspace = types.optional types.path;
        };
        run = types.path;
        args = types.list types.string { default = [ ]; };
        network = types.bool { default = false; };
      };

      secretArgs = { args }: {
        token = {
          type = types.string;
          safe = [ args.checkout args.args ];
        };
      };

      steps = { args, secretArgs }: rec {
        src = gitClone {
          token = secretArgs.token;
          checkout = args.checkout;
        };

        edit = run {
          run = args.run;
          args = args.args;
          network = args.network;
          mounts.work = src.dir;
        };

        diff = run {
          run = module.packages.git-diff;
          mounts.work = edit.mounts.work;
          outputs = {
            diff = types.path;
            hasChanges = types.bool;
          };
        };
      };

      outputs = { steps }: {
        inherit (steps.diff) diff hasChanges;
      };
    };

    # One comment on a pull request. `up` creates it, or edits the comment
    # whose id it stored last time.
    ghComment = resource {
      args = {
        pr = types.int;
        name = types.string;
        body = types.string;
      };

      secretArgs = { args }: {
        token = {
          type = types.string;
          safe = [ args.pr args.body ];
        };
      };

      outputs.url = types.string;

      # Scoped to the calling job: two jobs may each have a comment called
      # "plan" on the same pull request without colliding.
      key = { args, job }: {
        inherit (args) pr name;
        job = job.id;
      };

      up = module.packages.gh-comment-up;
      down = module.packages.gh-comment-delete;

      # notice.update { body }
      ops.update = module.packages.gh-comment-up;
    };

    # A branch plus the pull request for it. The branch is what identifies
    # it: brawl tracks the pull request by this key, not by the step's name.
    ghPr = resource {
      args = {
        base = types.string;
        branch = types.string;
        title = types.string;
        body = types.string;
        patch = types.path;
        recreate = types.bool { default = false; };
      };

      secretArgs = { args }: {
        token = {
          type = types.string;
          safe = [ args.base args.branch args.title args.body args.patch ];
        };
      };

      outputs = {
        number = types.int;
        url = types.string;
      };

      key = { args }: args.branch;

      # States the pull request can report after it is open. A step can
      # condition on one with `pr.on.merged` and read what it carries.
      events = {
        merged = {
          outputs = {
            commit = types.string;
          };
        };
        closed = { };
      };

      up = module.packages.gh-pr-up;
      down = module.packages.gh-pr-close;
    };

    # No `down`: a published release is never removed, and `up` refuses to
    # change one that already exists.
    ghRelease = resource {
      args = {
        tag = types.string;
        artifacts = types.attrs types.path;
      };

      secretArgs = { args }: {
        token = {
          type = types.string;
          safe = [ args.tag args.artifacts ];
        };
      };

      outputs.url = types.string;

      key = { args }: args.tag;

      up = module.packages.gh-release-up;
    };

    # No `down`: a status stays on its commit.
    ghCommitStatus = resource {
      args = {
        commit = types.string;
        context = types.string;
        passed = types.bool;
        description = types.string;
      };

      secretArgs = { args }: {
        token = {
          type = types.string;
          safe = [ args.commit args.passed args.description ];
        };
      };

      key = { args }: { inherit (args) commit context; };

      up = module.packages.gh-commit-status;
    };

    terraform = {
      # The stack is not safe: every change to it is reviewed, apart from
      # the kinds of change the credential's owners have chosen to auto-allow.
      plan = task {
        args = {
          stack = types.path;
        };

        secretArgs = { args }: {
          credentials = {
            type = types.string;
          };
        };

        steps = { args, secretArgs }: rec {
          plan = run {
            run = module.packages.terraform-plan;
            args = [ args.stack ];
            env.TF_CREDENTIALS = secretArgs.credentials;
            network = true;
            outputs = {
              hasChanges = types.bool;
              adds = types.int;
              changes = types.int;
              destroys = types.int;
              summary = types.string;
            };
            secretOutputs.file = types.path;
          };
        };

        outputs = { steps }: {
          inherit (steps.plan) hasChanges adds changes destroys summary;
        };

        # The plan file embeds values from state. It is stored encrypted and
        # can only be passed on through another step's `secretArgs`.
        secretOutputs = { steps }: {
          inherit (steps.plan) file;
        };
      };

      # The plan file is a secret produced by `plan`, so it arrives through
      # `secretArgs` like the credentials do.
      apply = task {
        args = { };

        secretArgs = { args }: {
          plan = {
            type = types.path;
          };
          credentials = {
            type = types.string;
          };
        };

        steps = { args, secretArgs }: rec {
          apply = run {
            run = module.packages.terraform-apply;
            args = [ secretArgs.plan ];
            env.TF_CREDENTIALS = secretArgs.credentials;
            network = true;
          };
        };

        outputs = { steps }: { };
      };
    };
  };
}
