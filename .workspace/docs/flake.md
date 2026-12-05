# The flake

The depot has one flake, at the top of the checkout. It holds the outputs of every project, each
under the project's [name](naming.md). A project is only evaluated when you ask for one of its
outputs, so building tether never reads anyone's dotfiles.

## In the monorepo

Every output has its project's name in front:

```sh
nix build .#tether                                  # tether's default package
nix build .#cargo-nix/docs                          # cargo-nix's `docs` package
nix develop .#cargo-nix                             # cargo-nix's dev shell
nix run .#tether/fmt                                # tether's formatter
nix build .#checks.x86_64-linux.cargo-nix/clippy    # one check
nix eval .#packages.x86_64-linux --apply builtins.attrNames    # every package's name
```

## In a workspace

A [workspace](workspaces.md) is its project's own flake, so the name can be left out. In a workspace
of cargo-nix:

```sh
nix build                                 # cargo-nix's default package
nix build .#docs
nix develop
nix build .#checks.x86_64-linux.clippy
```

The names with the project in front work there too. The projects in `.modules/` give no outputs in a
workspace.

## What the flake adds

| Output                             | What it is                                                          |
| ---------------------------------- | ------------------------------------------------------------------- |
| `nix develop`                      | The tools shell, with [`tupids`](projects.md#tupids)                |
| `nix fmt`                          | Formats every project, each with its own formatter                  |
| `apps.<system>.<name>/fmt`         | One project's formatter                                             |
| `checks.<system>.workspace`        | Fails when a [generated file](projects.md#generated-files) is stale |
| `checks.<system>.<name>/git-hooks` | A project's git hooks, run on all of its files                      |
| `buildJobs.<system>`               | What CI builds besides the checks, such as packages                 |

In a workspace, `nix develop` is the project's own dev shell, which includes the tools shell.
`nix flake check` does not build `buildJobs`.

The flake names `cache.tupids.dev` as a binary cache. nix asks before it uses it.

## Without flakes

A project can also be imported without flakes, see [`mod.nix`](mod-nix.md#without-flakes).
