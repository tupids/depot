{
  location = "";

  include = let
    folders = dir: let
      entries = builtins.readDir dir;
    in
      map (name: dir + "/${name}") (builtins.filter (name: entries.${name} == "directory") (builtins.attrNames entries));
    projects = folders ./projects;
    lacking = builtins.filter (dir: !builtins.pathExists (dir + "/mod.nix")) projects;
  in
    assert lacking == [] || throw "these projects have no mod.nix: ${toString (map baseNameOf lacking)}";
      [./infrastructure] ++ projects ++ builtins.filter (dir: builtins.pathExists (dir + "/mod.nix")) (folders ./users);

  outputs = {
    mkDprint,
    dprint-plugin-alejandra,
    lib,
    workspace,
    eachSystem,
    ...
  }: let
    invalid = (import ./.nix/modules.nix {inherit lib;}).invalidIncludes ./. (lib.attrValues workspace);
  in
    eachSystem ({
      pkgs,
      workspaceShell,
      ...
    }: {
      devShells.default = workspaceShell;

      # This check is in the root mod.nix because a view lacks that file, and only the monorepo has
      # every module and every source.
      checks.includes = pkgs.runCommand "workspace-includes" {} (
        if invalid == []
        then "touch $out"
        else ''
          ${lib.concatMapStrings (line: "echo ${lib.escapeShellArg line} >&2\n") invalid}
          exit 1
        ''
      );

      formatter =
        (mkDprint {
          inherit pkgs;
          src = ./.;
          plugins = with pkgs.dprint-plugins; [
            dprint-plugin-json
            dprint-plugin-markdown
            dprint-plugin-toml
            g-plane-pretty_yaml
            dprint-plugin-alejandra
          ];
        }).fmt;
    });
}
