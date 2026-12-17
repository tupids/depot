# Each member is one independent OpenTofu deployment, which an admin applies from their checkout
# (README.md).
{
  workspace = {};

  members = [./billing ./bootstrap ./runs-on];

  module = {
    inputs,
    mkDprint,
    mkDprintHook,
    mkGitHooks,
    src,
    ...
  }: {
    perSystem = {
      config,
      pkgs,
      ...
    }: {
      formatter = mkDprint {
        inherit pkgs;
        plugins = with pkgs.dprint-plugins; [
          inputs.dprint-plugin-alejandra
          inputs.dprint-plugin-shfmt
          dprint-plugin-markdown
          dprint-plugin-biome
          g-plane-pretty_yaml
        ];
      };

      gitHooks = mkGitHooks {
        inherit pkgs src;
        hooks = {
          dprint = mkDprintHook config.formatter;
          statix.enable = true;
          deadnix.enable = true;
          # nil reports unused bindings that deadnix misses, such as one whose name an
          # `inherit (x) name;` repeats.
          nil = {
            enable = true;
            settings.denyWarnings = true;
          };
        };
      };

      packages = import ./bootstrap {inherit pkgs;};
    };
  };

  # Stand-in rules, to see what brawl makes of the deployments. The roles are made up.
  brawl = {
    self,
    secret,
    changed,
    approval,
    any,
    github,
    terraform,
    ...
  }: let
    # A deployment is planned on a pull request that changes it, and applied once that is on main
    # and an admin has signed the plan off.
    deployment = name: let
      # The config is the same text whichever system builds it, so one build is named.
      stack = self.packages.x86_64-linux."${name}/config";
    in {
      "${name}-plan" = {
        on.pullRequest = {};

        steps = {
          event,
          steps,
          secrets,
        }: {
          touched = changed {
            since = event.base;
            of = stack;
          };

          plan = terraform.plan {
            when = steps.touched.changed;
            inherit stack;
            credentials = secrets.tfReadOnly.env;
          };

          comment = github.comment {
            when = steps.touched.changed;
            inherit (event) repo;
            pr = event.number;
            body = "Plan of ${name} for ${event.head}:\n${steps.plan.summary}";
            token = secrets.ghToken {pull_requests = "write";};
          };
        };

        # A pull request that leaves the deployment alone has no plan, and passes.
        require = {steps}: [(any [steps.touched.changed.not (steps.plan.destroys.eq 0)])];
        bypass = ["team:admins"];
      };

      "${name}-apply" = {
        on.push.branches = ["main"];
        # Two applies of one deployment would write the same state.
        lock = "${name}-apply";

        steps = {
          steps,
          secrets,
          ...
        }: {
          # Every push is planned, so a change that an earlier push left unapplied is picked up.
          plan = terraform.plan {
            inherit stack;
            credentials = secrets.tfReadOnly.env;
          };

          signoff = approval {
            when = steps.plan.hasChanges;
            from = ["team:admins"];
            message = steps.plan.summary;
            timeout = "24h";
          };

          apply = terraform.apply {
            when = steps.signoff.approved;
            inherit stack;
            plan = steps.plan.file;
            credentials = secrets.tfAdmin.env;
          };
        };
      };
    };
  in {
    # The keys are made up. The roles are in the project's own vault.
    secrets = {
      tfReadOnly = secret.awsRole {key = "tofu-plan";};
      tfAdmin = secret.awsRole {key = "tofu-apply";};
    };

    jobs = deployment "billing" // deployment "runs-on";
  };
}
