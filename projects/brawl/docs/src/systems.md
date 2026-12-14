# Platforms

`brawl.systems` are the systems a step can run on. Each run of a step picks one of them, by which
machines are free, so a step has to give the same result on any of them. Its program is a function
of the system:

```nix
hello = step {
  run = { system }: lib.getExe self.packages.${system}.default;
  args = [ event.version ];
};
```

A value that is not a function is the program on every system.

## What a program is handed

`brawl.args` gives, for each system, what every program is handed next to `system`. A project's own
`args` are merged over them by top name:

```nix
flake.brawl = {
  args = { system }: {
    pkgs = nixpkgs.legacyPackages.${system};
    scripts = self.packages.${system};
  };

  projects.default = { step }: {
    jobs.check.steps = { ... }: {
      lint = step { run = { pkgs }: lib.getExe pkgs.shellcheck; };
    };
  };

  projects.website = { step }: {
    args = { system }: { deno = nixpkgs.legacyPackages.${system}.deno; };
    jobs.check.steps = { ... }: {
      lint = step { run = { deno }: lib.getExe deno; args = [ "lint" ]; };
    };
  };
};
```

## The systems of a step

A step that can run on only some systems names them:

```nix
notarize = step {
  systems = [ "aarch64-darwin" ];
  run = { scripts }: lib.getExe scripts.notarize;
};
```

## Naming a system

A build that is data, such as a site or a coverage report, is built for one system and given to
every machine:

```nix
args = [ "deploy" "--dir=${self.packages.x86_64-linux.website}" ];
reports.unit = "${self.checks.x86_64-linux.tests.coverage}/lcov.info";
```
