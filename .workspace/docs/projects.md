# Projects

Each project is its own region of the repository. Its folder holds everything that is the project's,
and the project decides all of it: the language, the build, the formatter, the docs, the commit
style, whether and how AI agents may work on it. Nothing outside the folder sets rules for what is
inside. The same goes for a member's folder in `users/` and for `infrastructure/`.

What a project gives the depot is one file, its [`mod.nix`](mod-nix.md). In return it gets the pins,
the shared nixpkgs, CI and the cache.

A project never reaches into another one's folder. It names the other project in `workspace.depends`
and uses it by name.

## `tupids`

`tupids` is the depot's command. It is in every dev shell.

| Command                             | What it does                                          |
| ----------------------------------- | ----------------------------------------------------- |
| `tupids run <app> [-- args]`        | Runs an app of the module you are in, from its folder |
| `tupids run <modules>:<app>`        | Runs it in the modules whose name matches             |
| `tupids run -r <app>`               | Runs it in every module that has it                   |
| `tupids run --show <modules>:<app>` | Lists the apps that match, and runs nothing           |
| `tupids deps <npins args>`          | Changes the pins ([npins](npins.md))                  |
| `tupids repair`                     | Writes the generated files                            |
| `tupids hooks`                      | Picks the modules whose git hooks run, from a list    |
| `tupids hooks list`                 | Shows which modules have hooks, and which are on      |
| `tupids hooks install <modules>`    | Turns the hooks of modules on, in your checkout       |
| `tupids hooks uninstall <modules>`  | Turns them off                                        |
| `tupids hooks toggle <modules>`     | Flips them                                            |
| `tupids help [command]`             | The same as `--help`                                  |

### Running apps

An app is one a module defines in `apps`, or `fmt`, which every module with a formatter has.

```sh
tupids run fmt                      # format the module you are in
tupids run -r fmt                   # format every module, each with its own formatter
tupids run cargo-nix:fmt            # one module by name, from any folder
tupids run 'infrastructure*:fmt'    # infrastructure and its members
tupids run --show '*:*'             # every app there is
tupids run fmt -- --help            # what follows `--` goes to the app
```

`tupids r` is short for `tupids run`. In a workspace the modules are the project and its members.

### Git hooks

A module's [`gitHooks`](mod-nix.md#outputs-the-depot-adds) are off until you turn them on, and the
choice is for your checkout only.

```sh
tupids hooks                      # pick from a list: space flips, a flips all, u undoes, q leaves
tupids hooks list                 # which are on
tupids hooks install cargo-nix    # turn one on
tupids hooks install --all        # turn every one on
tupids hooks toggle cargo-nix     # flip one
tupids hooks uninstall --all      # turn every one off
```

The module names take the same `*` patterns as `run`, and `.` is the module at the top of the
checkout.

Before each commit, every module that is on runs its hooks on its own staged files.
`git commit --no-verify` skips them. CI runs the same hooks as each module's `git-hooks` check,
whether you turned them on or not.

### Completion

Tab completes commands, apps and module names. bash finds the completion by itself in a dev shell.
For zsh or fish, run `tupids --install-completion` once.

## Generated files

Two files in a module's folder are generated, and never edited by hand:

- `.workspace.toml` describes the module's [workspace](workspaces.md) to git ws. A module has one
  when its `mod.nix` has [`workspace`](mod-nix.md#workspace).
- `.envrc` makes [direnv](direnv.md) load the module's dev shell. A module has one when its
  `mod.nix` sets [`direnv = true;`](mod-nix.md#direnv).

After changing `workspace`, `direnv` or `members` in a `mod.nix`, write them again:

```sh
tupids repair
```

It also writes what every checkout ignores, such as `result` and `.direnv`, as a marked block in the
`.gitignore` of the monorepo's root and of each module with a workspace. The rest of that file is
yours.

The `workspace` check fails while one of them is missing or stale, and CI builds it:

```sh
nix build .#checks.x86_64-linux.workspace
```

## Adding a project

This is done in the monorepo. A workspace holds one project and cannot add another.

1. Make the project's folder: `projects/<name>/`, or `users/<login>/<name>/` for a project of your
   own.
2. Give it a `mod.nix`. `{}` is enough to start with.
3. Run `git add -N` on the new files, since nix only sees files git knows about.
4. Run `tupids repair`.
5. Add the project's owner to `CODEOWNERS`.

Every folder in `projects/` and in `users/` has to have a `mod.nix`. The one of `users/<login>/`
lists that person's projects, and a folder in there without a `mod.nix` is simply not part of the
flake.

### Bringing in an existing repository

`git subtree add` copies a repository into a folder as step 1, and keeps its history:

```sh
git subtree add --prefix=projects/<name> <repository> <branch>
git subtree add --prefix=projects/example https://github.com/someone/example.git main
```

Add `--squash` to bring it in as one commit without the history. The working tree has to be clean.
Then carry on with step 2.
