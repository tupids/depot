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

`brawl plan` checks the rules of a flake and prints its step graph:

```sh
brawl plan .
```

Clear errors are a priority. A problem names the exact part of the rule that is wrong, says what was
expected, and shows the line it was written on:

```
error: `when`: expected a condition, got `yes` (string)
   ╭▸ flake.nix:30:24
   │
30 │                 when = "yes";
   │                        ━━━━━
   │
   ╰ note: in project `default`, job `nightly`, step `report`
```

`--system` plans for the systems it names, in place of `brawl.systems`.

## The step graph

The graph has every step of every job, with:

- `needs`, the steps it reads and so runs after.
- `definition`, a hash of the step that changes with anything about it, a new build included.
- `usages`, every secret that reaches one of its programs, directly or through another step's
  `secretOut`, with a hash of the program it reaches.

A secret of a project's own vault is listed under that project, with every usage of it. A secret of
the repository's vault or of a custom vault is listed at the top.

`brawl diff old.json new.json` compares two graphs, to show in a review how a change affects CI. It
lists every value of the rules that changed, new builds included, and every usage of a secret that
was added, removed or reaches a program that changed, under its secret. A usage of a secret is the
only change that needs an approval. `--json` prints the same as JSON.

```
project default (changed)
  step preview.notice (changed)
    /resource/create/network
      - true
      + false
```

`brawl render` draws a graph as a mermaid flowchart, with `--format dot` for Graphviz, or with
`--format d2` for [D2](https://d2lang.com). Nodes take the shapes of a flowchart: the trigger is a
terminal, a step a process, a `together` a predefined process, a resource stored data, an approval
or `changed` a decision, an `each` or `follow` a loop, and a secret data. A solid arrow runs from a
step to the steps that need it, and a dashed arrow brings a secret, or a step's secret output, to
the step given it:

```sh
brawl plan . | brawl render
```

`--project` and `--job` draw only the projects and jobs they name, and each can be given more than
once.

A job that plans a change, waits for a sign-off, then applies it with the plan's secret output,
drawn with `--format d2`:

```d2
direction: right
"/infrastructure": {
  "billing-apply": {
    t1: "push · trigger" { shape: oval }
    n2: "apply · step"
    s5: "secret · project/tofu-apply" { shape: parallelogram }
    n3: "plan · step"
    s6: "secret · project/tofu-plan" { shape: parallelogram }
    n4: "signoff · approval" { shape: diamond }
    n3 -> n2
    n4 -> n2
    n3 -> n2: "secretOut.file" { style.stroke-dash: 3 }
    s5 -> n2: { style.stroke-dash: 3 }
    t1 -> n3
    s6 -> n3: { style.stroke-dash: 3 }
    n3 -> n4
  }
}
```
