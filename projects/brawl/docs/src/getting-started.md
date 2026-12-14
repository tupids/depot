# Getting started

A flake gives its rules as its `brawl` output, and needs no input for it. With
[flake-parts](https://flake.parts):

```nix
{
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-parts.url = "github:hercules-ci/flake-parts";
  };

  outputs = inputs @ { self, nixpkgs, flake-parts, ... }: let
    inherit (nixpkgs) lib;
    systems = [ "x86_64-linux" "aarch64-linux" ];
  in
    flake-parts.lib.mkFlake { inherit inputs; } {
      inherit systems;

      perSystem = { pkgs, ... }: {
        packages.default = pkgs.hello;
      };

      flake.brawl = {
        inherit systems;
        args = { system }: {
          pkgs = nixpkgs.legacyPackages.${system};
          scripts = self.packages.${system};
        };

        projects.default = { step }: {
          jobs.nightly = {
            on.schedule.cron = "0 3 * * *";
            steps = { event }: {
              report = step {
                run = { scripts }: lib.getExe scripts.default;
                args = [ "--greeting" "nightly build of ${event.sha}" ];
              };
            };
          };
        };
      };
    };
}
```

- `systems` are the systems a step can run on. Each run picks one of them.
- `args` is what every program is handed, for each system ([Platforms](systems.md)).
- `projects.<name>` is a project's rules. They return its `jobs`, `secrets` and `coverage`. A
  project named `default` is shown under the name of the repository.

## Planning

`brawl plan` prints the plan of a flake. `--check` checks it instead, and prints each problem with
the line of its rule:

```sh
brawl plan --check .
```

Clear errors are a priority. A problem names the exact part of the rule that is wrong, says what was
expected, and points at the file and line it was written on:

```
error: `projects.default.jobs.nightly.steps.report.when` takes a condition, and is given string
  at flake.nix:30:17
```

`--system` plans for the systems it names, in place of `brawl.systems`.
