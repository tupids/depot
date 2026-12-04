# RunsOn, self-hosted GitHub Actions runners, through its OpenTofu module.
# https://runs-on.com/docs/maintenance/configuration/flex/terraform/
{
  module = {inputs, ...}: {
    imports = [
      (import ../tofu/deployment.nix "infrastructure/runs-on" {
        modules = [../tofu/aws.nix ./vpc.nix ./runs-on.nix];
        # Linked next to the config, so `tofu init` downloads nothing.
        links.".modules/runs-on" = inputs.runs-on-terraform;
        providers = p: [p.hashicorp_aws p.hashicorp_random p.hashicorp_time];
      })
    ];
  };
}
