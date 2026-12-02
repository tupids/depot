# tupids infrastructure

OpenTofu deployments in one AWS account (`eu-central-1`), each with its own encrypted state in the
`tofu-state` R2 bucket.

| Deployment  | What                                                                                         |
| ----------- | -------------------------------------------------------------------------------------------- |
| `bootstrap` | The buckets, the `infrastructure` GitHub environment and the credentials the others run with |
| `billing`   | A monthly AWS budget alert                                                                   |
| `runs-on`   | RunsOn runners for CI                                                                        |

## Deploying

`deploy.yml` plans and applies one deployment, with an admin's approval for each step:

```sh
gh workflow run deploy.yml -f deployment=infrastructure/runs-on
```

An admin can also apply from their checkout. Bootstrap is only ever applied this way:

```sh
nix run .#infrastructure/deploy -- runs-on      # flags go to tofu apply
nix run .#infrastructure/bootstrap              # apply
nix run .#infrastructure/bootstrap -- plan      # or any other tofu command line
```

## Admins

To run `bootstrap` or `deploy` you need:

- a PGP or age key listed in `bootstrap/secrets/.sops.yaml`
- a Cloudflare API token of your own in `bootstrap/.env` (see `bootstrap/.env.example`)
- AWS admin credentials
- `gh auth login` as an owner of the `tupids` org

What admins share (the state passphrase, the RunsOn licence key and email, the cache's signing key)
is in `bootstrap/secrets/secrets.json`, encrypted with sops:

```sh
nix run .#infrastructure/bootstrap/secrets           # edit
nix run .#infrastructure/bootstrap/secrets update    # after a change to .sops.yaml
```

To add an admin, add their key to `.sops.yaml` and run `update`. A PGP key has to be in your keyring
first (`curl https://github.com/<login>.gpg | gpg --import`). After removing one, change the secrets
as well.

## First setup

- Before the first bootstrap: write `secrets.json`, make the `tofu-state` bucket by hand and import
  it (`bootstrap -- import`), and on GitHub create the team `tupids/admins` and protect the default
  branch.
- After the first RunsOn deploy: confirm the SNS email, register the GitHub App from the
  `runs_on_entry_point` output, and allow repository-level self-hosted runners
  (https://runs-on.com/installation/flex/).
