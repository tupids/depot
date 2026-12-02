{
  pkgs,
  terranix,
  # The full name, e.g. "infrastructure/ci". The state lives at <name>/terraform.tfstate.
  name,
  modules,
  # Picks the providers from nixpkgs' terraform-providers, e.g. `p: [p.cloudflare_cloudflare]`.
  providers,
  extraArgs ? {},
  # Folders linked next to the config, as {path = source;}, for modules referenced by a relative
  # path. OpenTofu treats an absolute module path as a package of its own, so a module that reaches
  # into sibling folders (../other) has to be under the config's folder.
  links ? {},
}: let
  linkCommands = pkgs.lib.concatStrings (pkgs.lib.mapAttrsToList (path: source: ''
      mkdir -p "$(dirname ${pkgs.lib.escapeShellArg path})"
      ln -sfn ${source} ${pkgs.lib.escapeShellArg path}
    '')
    links);

  base = {
    # The scripts pass the bucket, endpoint and keys to `tofu init` from the TOFU_STATE_* variables,
    # so the AWS_* variables stay free for the aws provider and a fork keeps its state in its own
    # bucket. R2 is not AWS, so the AWS-only checks are skipped.
    # https://developers.cloudflare.com/terraform/advanced-topics/remote-backend/
    terraform.backend.s3 = {
      region = "auto";
      use_path_style = true;
      use_lockfile = true;
      skip_credentials_validation = true;
      skip_region_validation = true;
      skip_requesting_account_id = true;
      skip_metadata_api_check = true;
      skip_s3_checksum = true;
    };

    # State and saved plans hold the tokens deployments make, so they are encrypted before they
    # leave the machine. TF_VAR_state_passphrase sets the passphrase, at least 16 characters long.
    # https://opentofu.org/docs/language/state/encryption/
    variable.state_passphrase = {
      type = "string";
      sensitive = true;
    };
    terraform.encryption = {
      key_provider.pbkdf2.state.passphrase = "\${var.state_passphrase}";
      # In JSON syntax these are bare references. OpenTofu rejects "${...}" here at plan time, while
      # `tofu validate` accepts it.
      method.aes_gcm.state.keys = "key_provider.pbkdf2.state";
      state = {
        method = "method.aes_gcm.state";
        enforced = true;
      };
      plan = {
        method = "method.aes_gcm.state";
        enforced = true;
      };
    };
  };

  core = import "${terranix}/core/default.nix" {
    inherit pkgs extraArgs;
    modules = [base] ++ modules;
  };
  config = (pkgs.formats.json {}).generate "config.tf.json" core.config;

  # The providers are built in, so `tofu init` downloads nothing.
  tofu = pkgs.opentofu.withPlugins providers;

  # An empty command leaves the whole command line to the caller.
  script = command:
    pkgs.writeShellApplication {
      name =
        if command == ""
        then "tofu"
        else command;
      runtimeInputs = [tofu];
      text = ''
        ln -sf ${config} config.tf.json
        ${linkCommands}
        # A backend file, since the endpoint is a map, which -backend-config=key=value cannot set.
        # It holds the keys, so it is only readable by this user.
        (umask 077 && cat > state.tfbackend <<EOF
        bucket = "''${TOFU_STATE_BUCKET:-tofu-state}"
        key = ${builtins.toJSON "${name}/terraform.tfstate"}
        endpoints = { s3 = "$TOFU_STATE_ENDPOINT" }
        access_key = "$TOFU_STATE_ACCESS_KEY_ID"
        secret_key = "$TOFU_STATE_SECRET_ACCESS_KEY"
        EOF
        )
        # The backend file is written anew each run, so a folder initialised with other keys must
        # take it as given. Without -reconfigure, init stops and asks to migrate the state. Init
        # reports on stderr, so that stdout is only the command's, such as `show -json`.
        tofu init -input=false -reconfigure -backend-config=state.tfbackend >&2
        tofu ${command} "$@"
      '';
    };
in {
  inherit config tofu;
  plan = script "plan";
  apply = script "apply";
  destroy = script "destroy";
  show = script "show";
  output = script "output";
  # Any other command, such as `state push` or `import`.
  cli = script "";

  # The check should not have to build the store paths the config refers to, such as machine images
  # for other systems. Some providers stat files at validate time, so those values point at
  # /dev/null, except in `module` blocks, which validate reads.
  validate = pkgs.runCommand "validate" {nativeBuildInputs = [tofu pkgs.jq];} ''
    jq '. as $original
      | walk(if type == "string" and startswith("${builtins.storeDir}/") then "/dev/null" else . end)
      | if $original.module then .module = $original.module else . end' \
      ${pkgs.writeText "config.tf.json" (builtins.unsafeDiscardStringContext (builtins.toJSON core.config))} \
      > config.tf.json
    ${linkCommands}
    tofu init -backend=false -input=false
    tofu validate
    touch $out
  '';
}
