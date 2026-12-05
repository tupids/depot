# Names

A flake has one flat list of packages, one of checks, one of dev shells, and so on. Every module
writes into those lists, so the depot puts the module's name in front of what it defines. A
`mod.nix` writes plain names such as `default` and `docs`, and never the prefix.

## The module's name

The name is the module's folder in the monorepo, without `projects/` or `users/` in front.

| Folder                   | Name                     |
| ------------------------ | ------------------------ |
| `projects/tether`        | `tether`                 |
| `users/troy/dotfiles`    | `troy/dotfiles`          |
| `infrastructure`         | `infrastructure`         |
| `infrastructure/billing` | `infrastructure/billing` |
| the root                 | none                     |

## The rule

For an output `<x>` of a module `<name>`:

- `default` becomes `<name>`,
- anything else becomes `<name>/<x>`,
- and the root module's outputs keep their names.

| The module writes           | The flake has                      |
| --------------------------- | ---------------------------------- |
| tether's `packages.default` | `packages.<system>.tether`         |
| cargo-nix's `packages.docs` | `packages.<system>.cargo-nix/docs` |
| cargo-nix's `checks.clippy` | `checks.<system>.cargo-nix/clippy` |
| cargo-nix's `lib`           | `lib.cargo-nix`                    |
| tether's `formatter`        | `apps.<system>.tether/fmt`         |

The rule covers the outputs a flake is known to have: packages, checks, dev shells, apps, build
jobs, modules, overlays, templates and configurations. `lib` goes under the module's name whole. Any
other output does not reach the flake, and only a module that depends on this one can read it
([`mod.nix`](mod-nix.md#workspace)).

The names in deploy-rs's `deploy.nodes` get the prefix too. A name that two modules define is an
error.

## In a workspace

A workspace has its project's outputs twice: under the project's name, as in the monorepo, and with
no prefix. So `nix build .#cargo-nix/docs` works in both places, and `nix build .#docs` works in the
workspace.

## On the command line

A `/` in a name needs nothing special. A `.` has to be quoted, because nix reads it as the start of
the next attribute:

```sh
nix build .#cargo-nix/docs
nix build .#checks.x86_64-linux.cargo-nix/clippy
nix develop '.#"troy/troymoder.dev"'
```
