# Shared by the tests: a way to evaluate rules, and stand-ins for what a
# repository has.
{
  plan,
  hello,
}: rec {
  inherit hello plan;

  inherit (hello) system;

  named = names: value:
    builtins.listToAttrs (map (name: {
        inherit name;
        value = value name;
      })
      names);

  # Several projects, each given as its rules: a function of what rules
  # are written with.
  repo = projects:
    plan {
      systems = [system];
      inherit projects;
    };

  whole = rules: repo {default = rules;};
  root = rules: (whole rules).projects.default;

  drv = builtins.unsafeDiscardStringContext hello.drvPath;
  # `hello` as the plan holds it, and a program as a step holds it.
  built = {
    "$build" = {
      inherit drv;
      inherit (hello) name system;
    };
  };
  each = program: {${system} = program;};
  out = builtins.unsafeDiscardStringContext hello.outPath;

  # A job `j` that a pull request starts, and a secret of each kind.
  # `steps` is given what rules are written with next to what the steps of
  # a job are handed.
  job = steps: kit: {
    secrets = {
      key = kit.secret.raw {key = "k";};
      app = kit.secret.githubApp {
        vault = kit.vaults.repo;
        key = "a";
      };
      role = kit.secret.awsRole {
        vault = kit.vaults.custom "prod";
        key = "r";
      };
    };

    jobs.j = {
      on.pullRequest = {};
      steps = given: steps (kit // given);
    };
  };
  stepsOf = steps: (root (job steps)).jobs.j.steps;

  # A build of `name` for one system, as far as the plan reads one.
  fake = system: name: {
    type = "derivation";
    inherit name system;
    drvPath = "/nix/store/${system}-${name}.drv";
    outPath = "/nix/store/${system}-${name}";
  };
  twoSystems = ["aarch64-linux" "x86_64-linux"];
  # A flake's outputs with these packages on both systems, and fake nixpkgs as `legacyPackages`.
  flakeWith = packages: {
    packages = named twoSystems (system: named packages (fake system));
    legacyPackages = named twoSystems (system:
      named ["tool" "gh" "curl" "jq" "yq-go" "git" "dbmate" "postgresql" "netlify-cli" "terraform" "cargo"] (fake system)
      // {writeShellApplication = {name, ...}: fake system name;});
  };

  # A plan for `brawl check` to read, of the example of the document.
  sample = plan {
    systems = twoSystems;
    projects.billing = (import ./example.nix (flakeWith ["website" "migrations" "source" "billing-stack"])).brawl;
  };
}
