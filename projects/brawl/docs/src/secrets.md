# Secrets

A project declares its secrets by their names in the vault. Everything else is set in the panel:

```nix
secrets = {
  github = secret.githubApp "ci/github-app";
  deploy = secret.awsRole "ci/deploy";
  netlify = secret.raw "ci/netlify";
};
```

Steps are handed them under `secrets`, and pass them through `env` or `args`.

| Kind               | Is given to a step as                                                   |
| ------------------ | ----------------------------------------------------------------------- |
| `secret.raw`       | the value as it is: `secrets.netlify`                                   |
| `secret.githubApp` | a token of the scope asked for: `secrets.github { contents = "read"; }` |
| `secret.awsRole`   | the short-lived credentials of the role: `secrets.deploy.env`           |

```nix
publish = step {
  run = { pkgs }: lib.getExe pkgs.netlify-cli;
  args = [ "deploy" "--prod" ];
  env.NETLIFY_AUTH_TOKEN = secrets.netlify;
  env.GH_TOKEN = secrets.github { pull_requests = "write"; };
};

plan = step {
  run = { pkgs }: lib.getExe pkgs.opentofu;
  args = [ "plan" ];
  env = secrets.deploy.env;
};
```

A GitHub App scope takes the
[repository permissions of an app](https://docs.github.com/en/rest/apps/apps#create-an-installation-access-token-for-an-app),
each `read` or `write`, so each step gets only what it needs.

## Approving changes

Secrets are only handed to code someone has approved. If a step that uses a secret runs a program or
build that changed, it waits for approval in the panel first.

Wrap a build in `data` when the step uses it as files and never runs it, such as a site to upload.
Changes to it then skip the approval:

```nix
publish = step {
  run = { pkgs }: lib.getExe pkgs.netlify-cli;
  args = [ "deploy" "--prod" "--dir" (data self.packages.x86_64-linux.website) ];
  env.NETLIFY_AUTH_TOKEN = secrets.netlify;
};
```
