# Workspaces

A workspace is one project as a repository of its own.
[git ws](https://github.com/tupids/depot/tree/main/projects/git-ws) makes it from the monorepo, so
nobody has to download every project to work on one.

```sh
nix profile install github:tupids/depot#git-ws    # once, for the `git ws` command
git ws clone git@github.com:tupids/depot.git:projects/tether tether
cd tether
git pull    # plain git from here on
git push
```

Any module whose `mod.nix` has [`workspace`](mod-nix.md#workspace) can be cloned this way, with its
location in place of `projects/tether`.

One clone can show any of them, or the whole monorepo:

```sh
git ws switch projects/cargo-nix    # another project, and your work comes along
git ws switch /                     # the root's own files, without any project
git ws stop                         # the whole monorepo
git ws switch -                     # what was shown before
git ws enable                       # in a plain clone of the monorepo, makes it a workspace
```

## What a workspace holds

- The project's own files, at the top.
- The flake and `.workspace/`, the same as in the monorepo. These docs are in `.workspace/docs/`.
- Each project it depends on, in `.modules/<name>/`.

The history is the monorepo's own, with the same commit hashes. `git push` turns a commit made in
the workspace into a commit on the monorepo, with the paths put back.

## Working in a workspace

- `nix build` and `nix develop` mean the project, since its outputs are there with no name in front
  ([the flake](flake.md#in-a-workspace)).
- The other projects are not there, and neither are the monorepo's root files, such as `CODEOWNERS`
  and the CI workflow. CI still runs in the monorepo, on what you push.
- The projects in `.modules/` build as part of yours and give no outputs of their own.
- The flake and `.workspace/` are shared with every project. A change to them in a workspace is a
  change to the whole monorepo once pushed.
- To see another project in your workspace only, add it and lay the workspace out again:
  `git ws edit add /projects/cargo-nix`, then `git ws switch`
  ([git ws](https://github.com/tupids/depot/tree/main/projects/git-ws#only-in-your-checkout)). In a
  workspace of your `users/<login>/` folder, `git ws edit add ./dotfiles` brings one of your
  projects in. The edit stays in your checkout, because `tupids repair` writes `.workspace.toml`.
- nix reports the tree of a workspace as dirty, also when git says it is clean. What it builds is
  the same.

The same project is in a different place depending on who looks at it: under `projects/` in the
monorepo, in `.modules/` in another project's workspace, in the nix store for someone outside. So a
project never uses a path to another one. It asks for it by name
([`mod.nix`](mod-nix.md#workspace)).

## When git refuses a command

A commit can change more than your workspace shows, such as one that also touches another project.
Your workspace only has its part of that commit, so `git reset`, `git commit --amend`, `git rebase`,
`git cherry-pick` and `git revert` would lose the rest. They are refused for such a commit:

```
error: 04db8bb4 changes files outside of the workspace `/projects/tether`
  switch to a workspace which shows all the files, or stop the workspace with `git ws stop`
  to see the files: git --no-replace-objects show --stat 04db8bb4
```

Do it on the whole monorepo, then come back:

```sh
git ws stop        # every file is shown
git reset HEAD~    # the command that was refused
git ws switch -    # the project again
```

`git commit`, `git push` and a `git pull` that merges are never refused this way.
[git ws](https://github.com/tupids/depot/tree/main/projects/git-ws#a-commit-that-changes-files-outside-the-view)
has the details.
