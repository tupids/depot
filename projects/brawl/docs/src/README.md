# brawl

brawl is a CI system designed for nix projects of any scale. It is still a work in progress. See
[Goals](goals.md) for what is planned.

## The idea

The design philosophy is that CI is reactive. A job is a graph of steps, and nix knows what each
step reads and what it hands to the next. When something changes, only the steps the change reaches
run again, similar to how frontend web frameworks like Solid or Svelte update only the parts of a
page when their signals change.

A step depends on another by reading what it returns, so there is no `needs:` list:

```nix
steps = { steps, ... }: {
  plan = step {
    run = { scripts }: lib.getExe scripts.terraform-plan;
    out.changes = types.int;
  };
  apply = step {
    when = steps.plan.changes.gt 0;
    run = { scripts }: lib.getExe scripts.terraform-apply;
  };
};
```
