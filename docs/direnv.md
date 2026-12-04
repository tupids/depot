# direnv

[direnv](https://direnv.net) loads a project's dev shell when you `cd` into its folder, so its tools
are on your `PATH` without running `nix develop`. It is optional. Without it:

```sh
nix develop .#tether    # in the monorepo
nix develop             # in tether's view
```

With it, allow the folder once:

```sh
cd projects/tether    # in a view, the top of the checkout
direnv allow
```

## Which shell loads

A module whose `mod.nix` sets [`workspace.direnv = true;`](mod-nix.md#workspace) loads its own
default dev shell. Its `.envrc` is [generated](projects.md#generated-files), so do not edit it.

In a folder without one, direnv uses the nearest one above. At the top of the monorepo that is the
tools shell, with `josh` and `tupids`. At the top of a view it is the project's shell.

The shell reloads when the flake, the workspace or the module's `mod.nix` changes.

## `.mod.envrc`

The module's own additions to its `.envrc`, committed with the project. tether's lists more files
that should reload the shell:

```sh
watch_file rust-toolchain.toml Cargo.toml Cargo.lock
```

## `.local.envrc`

Yours alone, and ignored by git everywhere in the depot. Use it for what should not be shared, such
as picking a different dev shell:

```sh
export NIX_SHELL=./minimal     # this module's devShells.minimal
export NIX_SHELL=cargo-nix     # another module's dev shell, by its name in the flake
```
