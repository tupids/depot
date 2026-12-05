# depot

The tupids monorepo.

## Why

depot is an experiment, with the goal of determining how well a single large scale monorepo works
for several people and several projects that have nothing to do with each other, when everything is
built with nix flakes.

In typical work or hobby environments people often split their work across multiple repos. Each with
their own ci, build-systems, dependencies.

depot tries the opposite. A single repo, one build tool, one set of pinned dependencies, one CI.

## Repository Structure

| Folder                              | What                                        |
| ----------------------------------- | ------------------------------------------- |
| [`projects/`](projects)             | One folder per project                      |
| [`users/`](users)                   | One folder per member, for their own things |
| [`infrastructure/`](infrastructure) | All infra for this project                  |
| [`.workspace/`](.workspace)         | Globally shared utilities                   |

[CODEOWNERS](CODEOWNERS) names the owner of each folder.

## Cloning

With git you get everything:

```sh
git clone git@github.com:tupids/depot.git
```

With [git view](projects/git-view/README.md) you get one project as a repository of its own, called
a view. It has the project's files at the top, the monorepo's history, and what the project needs to
build: the flake, the pins and the projects it depends on.

```sh
nix profile install github:tupids/depot#git-view    # once, for the `git view` command
git view clone --view=projects/tether git@github.com:tupids/depot.git tether
```

Inside a view, plain `git pull` and `git push` work. A push goes back to this repository, with the
files put back under `projects/tether`. [docs/views.md](docs/views.md) has more on views.

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md) explains how the repository works and how a change gets in.
