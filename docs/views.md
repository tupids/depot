# Views

A view is one project as a repository of its own.
[git view](https://github.com/tupids/depot/tree/main/projects/git-view) makes it from the monorepo,
so nobody has to download every project to work on one.

```sh
nix profile install github:tupids/depot#git-view    # once, for the `git view` command
git view clone --view=projects/tether git@github.com:tupids/depot.git tether
cd tether
git pull    # plain git from here on
git push
```

Any module whose `mod.nix` sets [`workspace.view = true;`](mod-nix.md#workspace) can be cloned this
way, with its location in place of `projects/tether`.

One clone can show any of them, or the whole monorepo:

```sh
git view switch projects/cargo-nix    # another project, and your work comes along
git view stop                         # the whole monorepo
git view enable                       # in a plain clone of the monorepo, makes it a view
```

## What a view holds

- The project's own files, at the top.
- The flake and the workspace, the same as in the monorepo. These docs are in `.workspace/docs/`.
- Each project it depends on, in `.modules/<name>/`.

The history is the monorepo's own, with the same commit hashes. `git push` turns a commit made in
the view into a commit on the monorepo, with the paths put back.

## Working in a view

- `nix build` and `nix develop` mean the project, since its outputs are there with no name in front
  ([the flake](flake.md#in-a-view)).
- The other projects are not there, and neither are the monorepo's root files, such as `CODEOWNERS`
  and the CI workflow. CI still runs in the monorepo, on what you push.
- The projects in `.modules/` build as part of yours and give no outputs of their own.
- The flake and `.workspace/` are shared with every project. A change to them in a view is a change
  to the whole monorepo once pushed.
- nix reports the tree of a view as dirty, also when git says it is clean. What it builds is the
  same.

The same project is in a different place depending on who looks at it: under `projects/` in the
monorepo, in `.modules/` in another project's view, in the nix store for someone outside. So a
project never uses a path to another one. It asks for it by name
([`mod.nix`](mod-nix.md#dependencies)).
