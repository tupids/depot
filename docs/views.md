# Views

A view is one project as a repository of its own. [josh](https://josh-project.dev/docs/) makes it
from the monorepo, so nobody has to clone everything to work on one project.

```sh
josh clone ssh://git@github.com/tupids/depot.git :workspace=projects/tether tether
cd tether
josh pull    # in place of git pull
josh push    # in place of git push
```

`josh` is in every dev shell, and in nixpkgs for the first clone (`nix shell nixpkgs#josh`). Give it
the remote as a full URL. It reads the short `git@github.com:tupids/depot.git` form as a local path,
until [josh#1984](https://github.com/josh-project/josh/pull/1984) is merged.

Any module whose `mod.nix` sets [`workspace.josh = true;`](mod-nix.md#workspace) can be cloned this
way, with its location in place of `projects/tether`.

## What a view holds

- The project's own files, at the top.
- The flake and the workspace, the same as in the monorepo. These docs are in `.workspace/docs/`.
- Each project it depends on, in `.modules/<name>/`.

The history is the monorepo's, cut down to the commits that touch those files. `josh push` turns a
commit made in the view into a commit on the monorepo, with the paths put back.

## Working in a view

- `nix build` and `nix develop` mean the project, since its outputs are there with no name in front
  ([the flake](flake.md#in-a-view)).
- The other projects are not there, and neither are the monorepo's root files, such as `CODEOWNERS`
  and the CI workflow. CI still runs in the monorepo, on what you push.
- The projects in `.modules/` build as part of yours and give no outputs of their own.
- The flake and `.workspace/` are shared with every project. A change to them in a view is a change
  to the whole monorepo once pushed.

The same project is in a different place depending on who looks at it: under `projects/` in the
monorepo, in `.modules/` in another project's view, in the nix store for someone outside. So a
project never uses a path to another one. It asks for it by name
([`mod.nix`](mod-nix.md#dependencies)).
