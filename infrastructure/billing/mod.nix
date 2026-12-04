# A monthly AWS budget alert and cost anomaly detection, in a deployment of its own so that no other
# can take them down.
{
  module = import ../tofu/deployment.nix "infrastructure/billing" {
    modules = [../tofu/aws.nix ./budget.nix ./anomalies.nix];
    providers = p: [p.hashicorp_aws];
  };
}
