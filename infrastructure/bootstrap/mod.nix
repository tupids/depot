# What the other deployments run with. It makes their credentials, and an admin applies it with
# `nix run .#infrastructure/bootstrap`.
{
  members = [./secrets];

  module = import ../tofu/deployment.nix "infrastructure/bootstrap" {
    modules = [./state.nix ./cache.nix ./environment.nix];
    providers = p: [p.cloudflare_cloudflare p.hashicorp_aws p.integrations_github];
  };
}
