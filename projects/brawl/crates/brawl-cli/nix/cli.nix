# The plan that `brawl plan` makes of a flake's `brawl` output. `systems` are the ones `--system`
# named, which replace those of the output.
{systems}: brawl: let
  projects = brawl.projects or (throw "brawl: the `brawl` output has no `projects`, which hold the rules of each project.");
  systems' =
    if systems != []
    then systems
    else brawl.systems or (throw "brawl: the `brawl` output names no `systems` to run steps on, and no `--system` was given.");
in
  import ./plan.nix {
    systems = systems';
    inherit projects;
    args = brawl.args or (_: {});
  }
