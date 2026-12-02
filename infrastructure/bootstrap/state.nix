# The R2 bucket every deployment keeps its state in, this one included. The passphrase the states
# are encrypted with (.nix/tofu.nix) is in secrets/secrets.json, since a passphrase made here would
# be locked inside the state it opens.
{...}: {
  terraform.required_providers.cloudflare = {
    source = "cloudflare/cloudflare";
    version = "~> 5.0";
  };

  resource.cloudflare_r2_bucket.state = {
    account_id = (import ../settings.nix).cloudflareAccountId;
    name = "tofu-state";
  };
}
