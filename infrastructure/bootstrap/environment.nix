# The GitHub environment every tupids deployment runs in, and the credentials in it. Only bootstrap
# manages them.
{lib, ...}: let
  settings = import ../settings.nix;
  repository = "depot";
  environment = "infrastructure";
  account = settings.cloudflareAccountId;

  # Values of secrets/secrets.json, copied into the environment as TF_VAR_<name>.
  secretInputs = ["runs_on_license_key"];
  variableInputs = ["runs_on_email"];

  # R2's S3 keys are a token's id and the SHA-256 of its value.
  # https://developers.cloudflare.com/r2/api/tokens/
  secrets =
    {
      TOFU_STATE_ACCESS_KEY_ID = "\${cloudflare_account_token.state.id}";
      TOFU_STATE_SECRET_ACCESS_KEY = "\${sha256(cloudflare_account_token.state.value)}";
      TF_VAR_state_passphrase = "\${var.state_passphrase}";
    }
    // lib.genAttrs' secretInputs (name: lib.nameValuePair "TF_VAR_${name}" "\${var.${name}}");

  variables =
    {
      TOFU_STATE_ENDPOINT = "https://${account}.r2.cloudflarestorage.com";
      TOFU_STATE_BUCKET = "\${cloudflare_r2_bucket.state.name}";
      AWS_ROLE_ARN = "\${aws_iam_role.deploy.arn}";
      AWS_REGION = settings.region;
    }
    // lib.genAttrs' variableInputs (name: lib.nameValuePair "TF_VAR_${name}" "\${var.${name}}");
in {
  terraform.required_providers = {
    github = {
      source = "integrations/github";
      version = "~> 6.0";
    };
    aws = {
      source = "hashicorp/aws";
      version = "~> 6.0";
    };
  };

  # The GitHub provider reads GITHUB_TOKEN, which bootstrap.sh takes from `gh auth token`.
  provider.github.owner = "tupids";
  provider.aws.region = settings.region;

  variable =
    lib.genAttrs variableInputs (_: {type = "string";})
    // lib.genAttrs secretInputs (_: {
      type = "string";
      sensitive = true;
    });

  data.github_team.admins.slug = "admins";
  data.cloudflare_zone.tupids.filter.name = "tupids.dev";
  data.aws_caller_identity.current = {};

  resource.github_repository_environment.${environment} = {
    inherit repository environment;
    deployment_branch_policy = [
      {
        protected_branches = true;
        custom_branch_policies = false;
      }
    ];
    reviewers = [{teams = ["\${data.github_team.admins.id}"];}];
  };

  resource.github_actions_environment_secret = lib.mapAttrs' (name: value:
    lib.nameValuePair (lib.toLower name) {
      inherit repository value;
      environment = "\${github_repository_environment.${environment}.environment}";
      secret_name = name;
    })
  secrets;

  resource.github_actions_environment_variable = lib.mapAttrs' (name: value:
    lib.nameValuePair (lib.toLower name) {
      inherit repository value;
      environment = "\${github_repository_environment.${environment}.environment}";
      variable_name = name;
    })
  variables;

  # Cloudflare names permission groups, and a token takes their ids.
  # https://developers.cloudflare.com/fundamentals/api/reference/permissions/
  data.cloudflare_account_api_token_permission_groups_list.workers_r2_storage_bucket_item_write = {
    account_id = account;
    name = "Workers R2 Storage Bucket Item Write";
  };

  # The deployments' key for the state bucket, and nothing else in the account.
  resource.cloudflare_account_token.state = {
    account_id = account;
    name = "tupids tofu-state";
    policies = [
      {
        effect = "allow";
        permission_groups = [{id = "\${data.cloudflare_account_api_token_permission_groups_list.workers_r2_storage_bucket_item_write.result[0].id}";}];
        resources = "\${jsonencode({\"com.cloudflare.edge.r2.bucket.${account}_default_\${cloudflare_r2_bucket.state.name}\" = \"*\"})}";
      }
    ];
  };

  resource.aws_iam_openid_connect_provider.github = {
    url = "https://token.actions.githubusercontent.com";
    client_id_list = ["sts.amazonaws.com"];
  };

  # Deploy jobs assume the role through GitHub's OIDC token, which names the environment. Admins of
  # the AWS account may assume it too, for local applies (deploy.sh).
  resource.aws_iam_role.deploy = {
    name = "tupids-${environment}";
    assume_role_policy = builtins.toJSON {
      Version = "2012-10-17";
      Statement = [
        {
          Effect = "Allow";
          Action = "sts:AssumeRoleWithWebIdentity";
          Principal.Federated = "\${aws_iam_openid_connect_provider.github.arn}";
          Condition.StringEquals = {
            "token.actions.githubusercontent.com:aud" = "sts.amazonaws.com";
            "token.actions.githubusercontent.com:sub" = "repo:tupids/${repository}:environment:${environment}";
          };
        }
        {
          Effect = "Allow";
          Action = "sts:AssumeRole";
          Principal.AWS = "arn:aws:iam::\${data.aws_caller_identity.current.account_id}:root";
        }
      ];
    };
  };

  # RunsOn's stack makes EC2, IAM and many other kinds of resources.
  resource.aws_iam_role_policy_attachment.deploy = {
    role = "\${aws_iam_role.deploy.name}";
    policy_arn = "arn:aws:iam::aws:policy/AdministratorAccess";
  };

  # What deploy.sh exports for a local apply.
  output.environment = {
    sensitive = true;
    value = secrets // variables;
  };
}
