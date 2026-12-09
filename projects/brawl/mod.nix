{
  workspace = { };

  module = { inputs, lib, mkDprint, mkDprintHook, mkGitHooks, src, ... }:
    let
      plan = import ./nix/plan.nix;
    in
    {
      flake.lib = { inherit plan; };

      perSystem = { config, pkgs, ... }: {
        # Stand-ins for the scripts of the shipped actions, which are not written yet. They let rules
        # that use those actions evaluate, and each one fails when it is run.
        packages = lib.genAttrs [
          "git-diff"
          "gh-comment-up"
          "gh-comment-delete"
          "gh-pr-up"
          "gh-pr-close"
          "gh-release-up"
          "gh-commit-status"
          "terraform-plan"
          "terraform-apply"
        ]
          (name: pkgs.writeShellScriptBin name ''
            echo "${name} is not written yet" >&2
            exit 1
          '');

        checks.tests =
          let
            tests = import ./nix/tests.nix { inherit plan; inherit (pkgs) hello; };
            failed = lib.attrNames (lib.filterAttrs (_: holds: !holds) tests);
          in
          if failed == [ ] then pkgs.emptyFile else throw "brawl: these tests fail: ${toString failed}";

        formatter = mkDprint {
          inherit pkgs;
          plugins = [
            pkgs.dprint-plugins.dprint-plugin-markdown
            {
              name = "dprint-plugin-exec";
              version = "0.9.0";
              zip = inputs."dprint-plugin-exec-${pkgs.stdenv.hostPlatform.system}";
            }
          ];
          # The exec plugin runs nixpkgs-fmt.
          path = [ pkgs.nixpkgs-fmt ];
        };

        gitHooks = mkGitHooks {
          inherit pkgs src;
          hooks = {
            dprint = mkDprintHook config.formatter;
            deadnix = {
              enable = true;
              # The engine reads the names a function asks for, as in `{ event }:` and
              # `{ args }:`, so a name the body never uses still decides what it is called with.
              settings.noLambdaPatternNames = true;
            };
          };
        };
      };
    };
}
