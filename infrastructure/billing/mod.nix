# A monthly AWS budget alert, in a deployment of its own so that no other can take it down.
{
  module = import ../tofu/deployment.nix "infrastructure/billing" {
    modules = [../tofu/aws.nix ./budget.nix];
    providers = p: [p.hashicorp_aws];
  };
}
