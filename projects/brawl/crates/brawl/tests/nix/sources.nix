# `sources` says where each part of a plan was written.
{
  repo,
  whole,
  job,
  ...
}: let
  # True if `place` is `down` lines below the line `sources` of `test` is written on.
  at = test: down: place:
    place
    != null
    && builtins.match ".*tests/nix/sources\\.nix" place.file != null
    && place.line == (builtins.unsafeGetAttrPos "sources" test).line + down;
  step = "/projects/default/jobs/j/steps/a";

  field = {
    sources =
      (whole (job ({step, ...}: {
        a = step {
          run = "sh";
          network = true;
        };
      }))).sources;
  };
  # A field brawl replaces: `steps` is a function, and is written as what it returns.
  replaced = {
    sources =
      (whole (_: {
        jobs.j = {
          on.dispatch = {};
          steps = _: {};
        };
      })).sources;
  };
  slash = {
    sources = (repo {"/a/b" = _: {coverage.reports = {};};}).sources;
  };
in {
  field = at field 4 (field.sources."${step}/network" or null) && at field 2 (field.sources.${step} or null);
  replaced = at replaced 4 (replaced.sources."/projects/default/jobs/j/steps" or null);
  # A name is escaped the way a JSON pointer has it.
  pointer = at slash 0 (slash.sources."/projects/~1a~1b/coverage/reports" or null);
  # An attribute brawl made was written nowhere an author can look.
  notBrawlsOwn = !(field.sources ? "${step}/kind") && !(field.sources ? "/version");
}
