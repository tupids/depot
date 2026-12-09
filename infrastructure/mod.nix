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
  brawl = {module, ...}: let
    # A deployment is planned on a pull request that changes it, and applied once that is on main
    # and an admin has signed the plan off.
    deployment = name: let
      stack = module.packages."${name}/config";
    in {
      "${name}-plan" = {
        types,
        actions,
        ...
      }: {
        inputs = {
          pr = types.int;
          head = types.string;
        };

        on.pullRequest = {
          changed = [stack];
          inputs = {event}: {
            pr = event.number;
            inherit (event) head;
          };

          gate = {
            require = {steps}: [(steps.plan.destroys.eq 0)];
            bypass = ["team:admins"];
          };
        };

        steps = {inputs, ...}: rec {
          plan = actions.terraform.plan {
            inherit stack;
            secretArgs = {tfReadOnly, ...}: {
              credentials = tfReadOnly;
            };
          };

          comment = actions.ghComment {
            secretArgs = {ghToken, ...}: {
              token = ghToken {pull_requests = "write";};
            };
            inherit (inputs) pr;
            name = "${name}-plan";
            body = "Plan of ${name} for ${inputs.head}:\n${plan.summary}";
          };
        };
      };

      "${name}-apply" = {
        approval,
        actions,
        ...
      }: {
        on = {
          push = {
            branch = "main";
            changed = [stack];
          };
          dispatch = {};
        };

        steps = _: rec {
          plan = actions.terraform.plan {
            inherit stack;
            secretArgs = {tfReadOnly, ...}: {
              credentials = tfReadOnly;
            };
          };

          signoff = approval {
            when = plan.hasChanges;
            timeout = "24h";

            teams = ["admins"];
            of = plan;
            message = plan.summary;
          };

          apply = actions.terraform.apply {
            when = signoff.status.is.approved;

            secretArgs = {tfAdmin, ...}: {
              plan = plan.file;
              credentials = tfAdmin;
            };
          };
        };
      };
    };
  in {
    secrets = {awsRole, ...}: {
      tfReadOnly = awsRole {
        secretArgs.issuer = "infrastructure/aws-issuer";
        role = "arn:aws:iam::000000000000:role/tofu-plan";
        owners = ["team:admins"];
      };

      tfAdmin = awsRole {
        secretArgs.issuer = "infrastructure/aws-issuer";
        role = "arn:aws:iam::000000000000:role/tofu-apply";
        owners = ["team:admins"];
      };
    };

    jobs = deployment "billing" // deployment "runs-on";
  };
}
