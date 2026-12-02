# The Nix binary cache at cache.tupids.dev, which flake.nix names as a substituter, and what
# .github/workflows/ci.yml uploads to it with. Nothing trims it.
{...}: let
  settings = import ../settings.nix;
  account = settings.cloudflareAccountId;
  repository = "depot";

  # R2's S3 keys are a token's id and the SHA-256 of its value.
  # https://developers.cloudflare.com/r2/api/tokens/
  secrets = {
    NIX_CACHE_ACCESS_KEY_ID = "\${cloudflare_account_token.cache.id}";
    NIX_CACHE_SECRET_ACCESS_KEY = "\${sha256(cloudflare_account_token.cache.value)}";
    NIX_CACHE_SIGNING_KEY = "\${var.cache_signing_key}";
  };
in {
  # The secret half of the `tupids-cache` key in flake.nix, from secrets/secrets.json.
  variable.cache_signing_key = {
    type = "string";
    sensitive = true;
  };

  resource.cloudflare_r2_bucket.nix_cache = {
    account_id = account;
    name = "nix-cache";
  };

  # Public read access, since Nix uses the cache as an HTTPS substituter. Cloudflare adds the
  # domain's DNS record itself.
  resource.cloudflare_r2_custom_domain.nix_cache = {
    account_id = account;
    bucket_name = "\${cloudflare_r2_bucket.nix_cache.name}";
    zone_id = "\${data.cloudflare_zone.tupids.zone_id}";
    domain = "cache.tupids.dev";
    enabled = true;
  };

  # CI's key for the cache bucket, and nothing else in the account.
  resource.cloudflare_account_token.cache = {
    account_id = account;
    name = "tupids nix-cache";
    policies = [
      {
        effect = "allow";
        permission_groups = [{id = "\${data.cloudflare_account_api_token_permission_groups_list.workers_r2_storage_bucket_item_write.result[0].id}";}];
        resources = "\${jsonencode({\"com.cloudflare.edge.r2.bucket.${account}_default_\${cloudflare_r2_bucket.nix_cache.name}\" = \"*\"})}";
      }
    ];
  };

  # Repository secrets, since CI runs on every push without an approval and so cannot use the
  # `infrastructure` environment. Whoever can push a branch can therefore upload to the cache.
  resource.github_actions_secret =
    builtins.mapAttrs (name: value: {
      inherit repository value;
      secret_name = name;
    })
    secrets;

  # The store `nix copy` uploads to. R2's region is `auto`.
  # https://developers.cloudflare.com/r2/api/s3/api/
  resource.github_actions_variable.nix_cache_upload = {
    inherit repository;
    variable_name = "NIX_CACHE_UPLOAD";
    value = "s3://\${cloudflare_r2_bucket.nix_cache.name}?endpoint=${account}.r2.cloudflarestorage.com&region=auto&compression=zstd";
  };
}
