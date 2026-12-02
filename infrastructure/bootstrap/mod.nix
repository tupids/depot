# What the other deployments run with. It makes their credentials, so only an admin applies it
# (`nix run .#infrastructure/bootstrap`) and .github/workflows/deploy.yml refuses it.
{
  location = "infrastructure/bootstrap";
  include = [./secrets];

  outputs = {...}: {
    deployments.default = {
      modules = [./state.nix ./cache.nix ./environment.nix];
      providers = p: [p.cloudflare_cloudflare p.hashicorp_aws p.integrations_github];
    };
  };
}
