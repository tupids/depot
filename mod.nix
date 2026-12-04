{
  workspace.direnv = true;

  members = let
    folders = dir: let
      entries = builtins.readDir dir;
    in
      map (name: dir + "/${name}") (builtins.filter (name: entries.${name} == "directory") (builtins.attrNames entries));
    projects = folders ./projects;
    lacking = builtins.filter (dir: !builtins.pathExists (dir + "/mod.nix")) projects;
  in
    assert lacking == [] || throw "these projects have no mod.nix: ${toString (map baseNameOf lacking)}";
      [./infrastructure]
      ++ projects
      # A member's folder holds their projects, and one without a mod.nix is not part of the flake.
      ++ builtins.filter (dir: builtins.pathExists (dir + "/mod.nix")) (builtins.concatMap folders (folders ./users));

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
}
