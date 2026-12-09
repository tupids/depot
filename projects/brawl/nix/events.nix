{ ... }:
{
  # What each kind of trigger hands to its `inputs = { event }: …` mapping.
  # Brawl builds these from the forge's webhooks; a project cannot add fields.
  #
  # A trigger with no entry here has no event: schedule, dispatch and job
  # triggers get their inputs another way.
  brawl.events = { types, ... }: {
    pullRequest = {
      number = types.int;
      base = types.string;
      head = types.string;
      state = types.enum { values = [ "open" "closed" "merged" ]; };
    };

    push = {
      branch = types.string;
      before = types.string;
      after = types.string;
    };
  };
}
