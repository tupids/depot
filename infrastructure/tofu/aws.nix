# Credentials come from the AWS_* environment: the deploy role, which deploy jobs assume through
# GitHub's OIDC token and deploy.sh as an admin.
{...}: {
  terraform.required_providers.aws = {
    source = "hashicorp/aws";
    version = "~> 6.45";
  };

  provider.aws.region = (import ../settings.nix).region;
}
