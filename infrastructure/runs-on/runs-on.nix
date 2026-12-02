# RunsOn's flex module, from the npins pin runs-on-terraform, which mod.nix links to
# .modules/runs-on.
{...}: {
  variable = {
    runs_on_email.type = "string";
    runs_on_license_key = {
      type = "string";
      sensitive = true;
    };
  };

  module.runs_on = {
    source = "./.modules/runs-on/modules/flex";
    github_organization = "tupids";
    license_key = "\${var.runs_on_license_key}";
    # Receives cost and alert reports once its AWS confirmation email is accepted.
    email = "\${var.runs_on_email}";
    vpc_id = "\${aws_vpc.runs_on.id}";
    public_subnet_ids = "\${local.public_subnet_ids}";
  };

  # Open it after the first apply to register RunsOn's GitHub App.
  output.runs_on_entry_point.value = "\${module.runs_on.ingress.url}";
}
