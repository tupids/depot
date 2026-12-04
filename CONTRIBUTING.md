# Contributing

This page is for anyone who changes something in depot: how the repository is put together, the
commands you will use, and how a change gets in. Each topic has a page in [docs/](docs/README.md)
with the details, and this page links to them.

## What you need

Nix with flakes turned on. Everything else comes from the dev shells.

Clone the whole repository with git, or one project with josh. The [README](README.md#cloning) has
both commands.

## How the repository works

- **One flake.** `flake.nix` at the top is the only flake. It collects every project's outputs, so
  one `nix` command reaches all of them. [The flake](docs/flake.md) explains how.
- **One `mod.nix` per project.** A project tells the workspace what it builds and what it depends on
  in its [`mod.nix`](docs/mod-nix.md). That file is the only thing a project has to follow.
  Language, build, formatter and commit style are the project's own choice
  ([Projects](docs/projects.md)).
- **Names carry the project.** A project's outputs get its name in front, such as `tether/clippy` or
  `troy/dotfiles/git-hooks`. [Names](docs/naming.md) has the rule.
- **Pinned dependencies.** Everything from outside is pinned once for all projects, and changed with
  `tupids deps` ([npins](docs/npins.md)).
- **Owners.** [CODEOWNERS](CODEOWNERS) names who owns each folder, and GitHub asks them to review a
  change to it. A project never reaches into another project's folder. It names the other project in
  `dependencies` and uses it by name.

## Everyday commands

```sh
nix develop                                       # the tools shell, with josh and tupids
nix develop .#tether                              # a project's dev shell
nix fmt                                           # format everything, each project by its own rules
nix build .#checks.x86_64-linux.tether/clippy     # build one check
```

`tupids` is the workspace's command, and every dev shell has it:

| Command         | What it does                                              |
| --------------- | --------------------------------------------------------- |
| `tupids run`    | Runs an app of a project, such as `tupids run fmt`        |
| `tupids deps`   | Changes the pins                                          |
| `tupids repair` | Writes the generated files, `workspace.josh` and `.envrc` |
| `tupids hooks`  | Picks the projects whose git hooks run before a commit    |
| `tupids help`   | Shows the help of a command                               |

[Projects](docs/projects.md#tupids) has every form of these.

With [direnv](docs/direnv.md) a project's dev shell loads when you enter its folder.

## Before you open a pull request

- Run `nix fmt`.
- Run `tupids repair` after you change `workspace`, `dependencies` or `members` in a `mod.nix`. The
  `workspace` check fails when a generated file is stale
  ([Generated files](docs/projects.md#generated-files)).
- Build the checks of what you touched. A project's checks are named `<project>/<check>`.

Git hooks are optional and off by default. `tupids hooks` turns them on for the projects you pick,
in your checkout only. A project that has hooks also runs them in CI as its `<project>/git-hooks`
check, so a change that skips the hooks still fails there
([`gitHooks`](docs/mod-nix.md#outputs-the-workspace-adds)).

## Pull requests

Changes go in through a pull request against `main`. [CI](.github/workflows/ci.yml) builds every
check and build job on `x86_64-linux` and `aarch64-linux`, and puts the results in the cache.

## Adding a project

A project is a folder under `projects/`, or under `users/<you>/`, with a `mod.nix`.
[Adding a project](docs/projects.md#adding-a-project) lists the steps, and shows how to bring in an
existing repository with `git subtree add`.

## Working in a view

A [view](docs/views.md) is one project cloned with josh. It has the same `flake.nix` and
`.workspace/`, so the commands above work there. Use `josh pull` and `josh push` in place of the git
commands. This page is not part of a view. The docs are, at `.workspace/docs/`.
