# `mod.nix`

A `mod.nix` says what a module builds and what it depends on. Every module has one at the top of its
folder. A module is a project, or a folder inside one that its parent lists in `members`.

The file is an attribute set with up to five fields, all optional. `{}` is a valid module.

```nix
{
  workspace.depends = ["projects/cargo-nix"];
  direnv = true;

  members = [./tools];

  module = {
    inputs,
    workspace,
    ...
  }: {
    perSystem = {
      pkgs,
      workspaceShell,
      ...
    }: {
      packages.default = pkgs.hello;
      checks.builds = pkgs.hello;
      devShells.default = pkgs.mkShell {inputsFrom = [workspaceShell];};
    };

    flake.nixosModules.default = ./module.nix;
  };
}
```

## `module`

What the module builds, as an ordinary [flake-parts](https://flake.parts) module. `perSystem` holds
what is built for each system, and `flake` holds the rest, such as `nixosModules`, `overlays` or
`lib`. Write the names plainly, such as `packages.default`. The depot puts the module's name in
front ([names](naming.md)).

The depot adds these arguments to flake-parts' own:

| Argument                                 | Where       | What it is                                                 |
| ---------------------------------------- | ----------- | ---------------------------------------------------------- |
| `inputs`                                 | top         | The pinned dependencies, by name ([npins](npins.md))       |
| `workspace`                              | top         | The modules this one depends on or has as members, by name |
| `workspace'`                             | `perSystem` | The same for the current system                            |
| `pkgs`                                   | `perSystem` | The nixpkgs package set every module shares                |
| `workspaceShell`                         | `perSystem` | The tools shell, for a dev shell's `inputsFrom`            |
| `src`                                    | top         | The module's own files                                     |
| `dir`                                    | top         | The module's folder, from the top of the checkout          |
| `mkDprint`, `mkDprintHook`, `mkGitHooks` | top         | Helpers for the formatter and the git hooks, shown below   |
| `flakes`                                 | top         | Helpers for pins that are flakes, shown under `inputs`     |

A pin is a source path, so `import inputs.rust-overlay` and `"${inputs.home-manager}/nixos"` both
work. `inputs.nixpkgs` is nixpkgs as a flake.

`src` is the module's folder without other projects and without what a workspace adds. It is the
same in the monorepo and in the module's workspace, so a check that reads it is not rebuilt when
another project changes.

`dir` is for a program that has to run in the module's folder, such as a dev script. It is `.` at
the top of a checkout, so it differs between the monorepo and the module's workspace:

```nix
cd "$(git rev-parse --show-toplevel)/${dir}"
```

A module that needs its own package set, for an overlay or for unfree packages, sets it the
flake-parts way:

```nix
perSystem = {system, ...}: {
  _module.args.pkgs = import inputs.nixpkgs {
    inherit system;
    config.allowUnfree = true;
  };
};
```

A module that builds for one system only sets `systems = ["x86_64-linux"];`.

### Outputs the depot adds

**`formatter`** is a program that formats the folder it runs in. It becomes the module's `fmt` app,
and `nix fmt` runs it. `mkDprint` makes one from dprint plugins and the folder's dprint config:

```nix
formatter = mkDprint {
  inherit pkgs;
  plugins = with pkgs.dprint-plugins; [dprint-plugin-markdown dprint-plugin-toml];
};
```

A dev shell that wants it on its `PATH` reads `config.formatter`.

**`gitHooks`** are the module's lints. `mkGitHooks` takes the hooks and settings of
[git-hooks.nix](https://github.com/cachix/git-hooks.nix):

```nix
module = {mkGitHooks, mkDprintHook, src, ...}: {
  perSystem = {config, pkgs, ...}: {
    gitHooks = mkGitHooks {
      inherit pkgs src;
      hooks = {
        dprint = mkDprintHook config.formatter;
        deadnix.enable = true;
      };
    };
  };
};
```

The hooks run in two places:

- Before a commit, on the staged files of the module, for anyone who turned them on with
  [`tupids hooks`](projects.md#tupids).
- In CI, on every file of `src`, as the module's `git-hooks` check. That check is what enforces the
  hooks. Leave `src` out and there is no check.

`mkDprintHook` runs the module's formatter as a hook, which makes the check fail on an unformatted
file.

The other outputs:

- `devShells.default` is the shell [direnv](direnv.md) loads in the module's folder.
- `apps` are the module's scripts, which [`tupids run`](projects.md#tupids) runs.
- `buildJobs` holds what CI builds besides the checks, such as the module's packages.

## `workspace`

Gives the module a [workspace](workspaces.md), so it can be cloned on its own. A module without the
field has none. A workspace leaves out the workspaces inside it, which are cloned on their own. So
the root's workspace has the root's files without any project.

```nix
workspace = {};                                # a workspace of the module alone
workspace.depends = ["projects/cargo-nix"];    # with the other projects it uses
```

`depends` lists the other projects this module uses, by their location. Each one is then in the
`workspace` argument under its name, with its outputs as that module wrote them:

```nix
workspace.cargo-nix.lib.fromCargoLock
workspace.cargo-nix.packages.${system}.generate
workspace'.cargo-nix.packages.generate
# the same, in perSystem
```

A module that is not in `depends` is not in the argument. Never write a path such as `../cargo-nix`,
because the other module is somewhere else in a workspace.

## `direnv`

`direnv = true;` makes [direnv](direnv.md) load the module's default dev shell.

`tupids repair` writes the files that `workspace` and `direnv` ask for
([generated files](projects.md#generated-files)).

## `members`

Folders below this one that are modules too, each with its own `mod.nix`:

```nix
members = [./billing ./runs-on];
```

A member's outputs become part of this module's, under the member's folder. `infrastructure/billing`
writes `packages.plan`, and the flake has `infrastructure/billing/plan`.

A parent can read its members through `workspace`, as `workspace.billing.packages.${system}.plan`. A
member cannot see its parent.

Do not load another `mod.nix` with flake-parts' `imports`. List its folder in `members`.

## `inputs`

Some code expects flake inputs, such as `inputs.home-manager.nixosModules.home-manager`, where the
pins are plain sources. `inputs` is a function that builds those from the pins. Its result is added
to the `inputs` the module gets.

```nix
inputs = {pins, flakes, ...}: {
  home-manager.nixosModules.home-manager = "${pins.home-manager}/nixos";
  # The pin's flake, called with these inputs. Its flake.lock is not read.
  nvf = flakes.call pins.nvf {inherit (flakes) nixpkgs;};
  # The pin's flake with its own flake.lock, where only nixpkgs is replaced.
  stylix = flakes.compat pins.stylix;
};
```

## How people use a module

From the monorepo, by name:

```sh
nix build .#example
nix develop .#example
nix build .#checks.x86_64-linux.example/builds
nix run .#example/fmt
```

From the project's workspace, with or without the name:

```sh
nix build
nix develop
nix build .#checks.x86_64-linux.builds
```

From outside, a workspace is an ordinary flake input. Its only input is `nixpkgs`, which a consumer
points at their own:

```nix
inputs.example.url = "<the workspace's repository>";
inputs.example.inputs.nixpkgs.follows = "nixpkgs";
```

### Without flakes

A project that people use without flakes adds a `default.nix` with one line:

```nix
(import ./.workspace {top = ./.;}).standalone
```

It works at the top of the project's workspace. It takes `pkgs` and `system`, both optional, and
returns what a consumer uses: `packages`, `lib`, `overlays`, `nixosModules`, `homeModules` and
`darwinModules`.

```nix
(import tether {inherit pkgs;}).nixosModules.default
(import cargo-nix {inherit pkgs;}).lib.fromCargoLock
```

The caller's `pkgs` is used for everything, so a project with unfree packages builds only when the
caller's nixpkgs config allows them.
