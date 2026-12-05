# The workspace

The workspace makes one flake out of every project in the depot. One `nix` command reaches all of
them, and each project can still be cloned and used on its own.

You are reading this in the monorepo, where these docs are in `docs/`, or in a [view](views.md),
where they are in `.workspace/docs/`. The pages say where the two differ.

| Page                    | Read it to                                                |
| ----------------------- | --------------------------------------------------------- |
| [Projects](projects.md) | Add a project, and use the `tupids` command               |
| [`mod.nix`](mod-nix.md) | Say what a project builds and what it depends on          |
| [The flake](flake.md)   | Build, run and check things from the command line         |
| [Names](naming.md)      | Find the name an output has in the flake                  |
| [Views](views.md)       | Clone one project on its own and work in it               |
| [direnv](direnv.md)     | Have a project's dev shell load when you enter its folder |
| [npins](npins.md)       | Add, update and use pinned dependencies                   |
