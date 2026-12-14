{
  workspace = {};
  direnv = true;

  members = let
    folders = dir: let
      entries = builtins.readDir dir;
    in
      map (name: dir + "/${name}") (builtins.filter (name: entries.${name} == "directory") (builtins.attrNames entries));
    # A person's folder under users/ is a module that lists their projects itself.
    listed = folders ./projects ++ folders ./users;
    lacking = builtins.filter (dir: !builtins.pathExists (dir + "/mod.nix")) listed;
  in
    assert lacking == [] || throw "these folders have no mod.nix: ${toString lacking}";
    # A workspace of the root has none of its members, so a folder that is absent is skipped.
      builtins.filter builtins.pathExists [./infrastructure] ++ listed;

  module = {
    inputs,
    mkDprint,
    mkDprintHook,
    mkGitHooks,
    src,
    ...
  }: {
    perSystem = {
      config,
      pkgs,
      workspaceShell,
      ...
    }: {
      devShells.default = workspaceShell;

      formatter = mkDprint {
        inherit pkgs;
        plugins = with pkgs.dprint-plugins; [
          dprint-plugin-json
          dprint-plugin-markdown
          dprint-plugin-toml
          g-plane-pretty_yaml
          inputs.dprint-plugin-alejandra
        ];
      };

      gitHooks = mkGitHooks {
        inherit pkgs src;
        # npins writes its folder.
        excludes = ["^\\.workspace/npins/"];
        hooks = {
          dprint = mkDprintHook config.formatter;
          deadnix.enable = true;
          # nil reports unused bindings that deadnix misses, such as one whose name an
          # `inherit (x) name;` repeats.
          nil = {
            enable = true;
            settings.denyWarnings = true;
          };
          statix = {
            enable = true;
            # statix looks through the whole folder it runs in, which at a commit is the top of
            # the checkout with every project in it.
            settings.ignore = ["infrastructure" "projects" "users" ".workspace/npins"];
          };
        };
      };
    };
  };

  # Stand-in rules, to see what brawl makes of the monorepo.
  brawl = {
    secret,
    coverage,
    github,
    ...
  }: {
    # The name of the stored key is made up.
    secrets.ghToken = secret.githubApp "ci/github-app";

    # A pull request gets one comment with the coverage of every project it changes.
    jobs.pr-coverage = {
      on.pullRequest = {};

      steps = {
        event,
        steps,
        secrets,
      }: {
        report = coverage {against = event.base;};

        comment = github.comment {
          when = steps.report.hasChanges;
          inherit (event) repo;
          pr = event.number;
          body = "Coverage for ${event.head}:\n${steps.report.markdown}";
          token = secrets.ghToken {pull_requests = "write";};
        };
      };
    };
  };
}
