# The parts of a plan that depend on a system: the program of a step, the
# systems it runs on, and what it is handed for each.
{
  plan,
  twoSystems,
  flakeWith,
  ...
}: let
  built = system: name: {
    "$build" = {
      inherit name system;
      drv = "/nix/store/${system}-${name}.drv";
    };
  };
  both = name: {
    aarch64-linux = built "aarch64-linux" name;
    x86_64-linux = built "x86_64-linux" name;
  };

  # The outputs of the flake the rules are in.
  self = flakeWith ["own"];

  whole = plan {
    systems = twoSystems;
    # Handed to every project, under what each one's own `args` give.
    args = {system}: {
      top = "top of ${system}";
      pkgs = throw "the project's own pkgs are handed instead";
    };
    projects.default = {step}: {
      # What a function of one system is handed next to the name of it.
      args = {system}: {pkgs = self.legacyPackages.${system};};
      jobs.j = {
        on.dispatch = {};
        steps = _: {
          tool = step {run = {system}: self.legacyPackages.${system}.tool;};
          own = step {run = {system}: self.packages.${system}.own;};
          same = step {run = "sh";};
          named = step {
            run = "sh";
            args = [self.packages.x86_64-linux.own];
          };
          # A function of one system is told which.
          told = step {run = {system, ...}: system;};
          given = step {run = {pkgs}: pkgs.tool;};
          top = step {run = {top}: top;};
          # A step that names its systems is made for those alone.
          only = step {
            systems = ["x86_64-linux"];
            run = {system}:
              if system == "x86_64-linux"
              then self.packages.${system}.own
              else throw "called for ${system}";
          };
        };
      };
    };
  };
  steps = whole.projects.default.jobs.j.steps;
in {
  listed = whole.systems == ["aarch64-linux" "x86_64-linux"];
  # A function is called once for each system, with what that system has.
  called = steps.tool.run == both "tool";
  ownModule = steps.own.run == both "own";
  repeated =
    steps.same.run
    == {
      aarch64-linux = "sh";
      x86_64-linux = "sh";
    };
  told =
    steps.told.run
    == {
      aarch64-linux = "aarch64-linux";
      x86_64-linux = "x86_64-linux";
    };
  given = steps.given.run == both "tool";
  top =
    steps.top.run
    == {
      aarch64-linux = "top of aarch64-linux";
      x86_64-linux = "top of x86_64-linux";
    };
  only = steps.only.run == {x86_64-linux = built "x86_64-linux" "own";} && steps.only.systems == ["x86_64-linux"];
  # A build a job refers to is the one of the system it names.
  named = steps.named.args == [(built "x86_64-linux" "own")];
}
