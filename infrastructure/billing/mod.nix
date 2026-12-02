# A monthly AWS budget alert, in a deployment of its own so that no other can take it down.
{
  location = "infrastructure/billing";

  outputs = {...}: {
    deployments.default = {
      modules = [../tofu/aws.nix ./budget.nix];
      providers = p: [p.hashicorp_aws];
    };
  };
}
