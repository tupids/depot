# Agent guidelines

Read [.workspace/AGENTS.md](.workspace/AGENTS.md) before you change anything. It has the rules for
working in depot: following each project's guidelines, what holds everywhere, how documentation is
written, and how to change the flake and `.workspace/`. All of it applies here.

This page only adds the layout of the monorepo.

## The layout

| Path                      | What it is                                                          |
| ------------------------- | ------------------------------------------------------------------- |
| `projects/<name>/`        | A project                                                           |
| `users/<login>/<name>/`   | A member's own project. A folder without a `mod.nix` is plain files |
| `users/<login>/mod.nix`   | Lists that member's projects                                        |
| `infrastructure/`         | The deployments CI and the cache run on, a project like the others  |
| `.workspace/`             | What makes one flake of all of these                                |
| `docs/`                   | How the depot works                                                 |
| `flake.nix`, `flake.lock` | The only flake. A project does not get one of its own               |
| `mod.nix`                 | In every project: what it builds and what it depends on             |
| `CODEOWNERS`              | The owner of each folder                                            |

Files outside every project belong to the root, which is a project too.

A project's outputs have its name in front, so tether's `clippy` check is
`checks.<system>.tether/clippy` and a project under `users/troy/` starts with `troy/`.

[CONTRIBUTING.md](CONTRIBUTING.md) is the short tour for people, and [docs/](docs/README.md)
explains each part of the depot.
