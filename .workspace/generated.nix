# The files `tupids repair` writes into a project's folder, and the check that they are current.
{
  lib,
  members,
  # True for a module with a default dev shell.
  hasShell,
}: let
  inherit (members) views tree;

  # The view.toml that git view lays the module's view out by: a path in the view, and the path in
  # the monorepo that is shown there. `location` is for .workspace/members.nix, and git view
  # ignores it. The lines are in the form dprint's TOML plugin leaves alone, because a project's
  # formatter covers this file.
  viewToml = m: let
    mappings =
      {
        "flake.nix" = "flake.nix";
        "flake.lock" = "flake.lock";
        ".workspace" = ".workspace";
        ".workspace/docs" = "docs";
      }
      // lib.listToAttrs (map (d: lib.nameValuePair ".modules/${d.name}" d.location) (members.needs m));
  in ''
    # `tupids repair` writes this file from the mod.nix files.
    location = ${builtins.toJSON m.location}

    [mappings]
    ${lib.concatStrings (lib.mapAttrsToList (key: value: "${builtins.toJSON key} = ${builtins.toJSON value}\n") mappings)}'';

  viewBuilt = pkgs: m: pkgs.writeText "view.toml" (viewToml m);

  # The file is read in place. Interpolating the folder would copy it to the store.
  viewFile = m: m.folder + "/view.toml";
  isView = m: lib.any (view: view.location == m.location) views;
  strays = lib.filter (m: !(isView m) && builtins.pathExists (viewFile m)) tree;

  envrc = ''
    # this file is generated do not modify it.
    # you can either add a `.local.envrc` which should be ignored in the vcs,
    # or a `.mod.envrc` which is an envrc specific for this project.
    source "$(git rev-parse --show-toplevel)/.workspace/envrc.sh"
  '';
  envrcFile = m: m.folder + "/.envrc";
  staleEnvrc = lib.filter (m: m.direnv && (!builtins.pathExists (envrcFile m) || builtins.readFile (envrcFile m) != envrc)) tree;
  strayEnvrc = lib.filter (m: !m.direnv && builtins.pathExists (envrcFile m)) tree;
  # .workspace/envrc.sh loads the module's default dev shell, so an .envrc without one fails.
  shellless = lib.filter (m: m.direnv && !(hasShell m)) tree;

  # Takes the top of the checkout as its argument.
  repair = pkgs:
    pkgs.writeShellScript "tupids-repair" ''
      set -euo pipefail
      top=$1
      ${commands pkgs}
    '';

  commands = pkgs: ''
    ${lib.concatMapStrings (m: ''
        install -m644 ${viewBuilt pkgs m} "$top/${m.dir}/view.toml"
      '')
      views}
    ${lib.concatMapStrings (m: ''
        rm "$top/${m.dir}/view.toml"
      '')
      strays}
    ${lib.concatMapStrings (m: ''
        install -m644 ${pkgs.writeText "envrc" envrc} "$top/${m.dir}/.envrc"
      '')
      staleEnvrc}
    ${lib.concatMapStrings (m: ''
        rm "$top/${m.dir}/.envrc"
      '')
      strayEnvrc}
  '';
in {
  inherit repair;

  check = pkgs:
    pkgs.runCommand "workspace-check" {} ''
      ${lib.optionalString (shellless != []) ''
        echo "${lib.concatMapStringsSep ", " (m: "${m.dir}/mod.nix") shellless} set workspace.direnv without a default dev shell." >&2
        exit 1
      ''}
      stale=""
      ${lib.concatMapStrings (m: ''
          cmp --silent ${viewBuilt pkgs m} ${
            if builtins.pathExists (viewFile m)
            then viewFile m
            else "/dev/null"
          } || stale="''${stale:+$stale, }${m.dir}/view.toml"
        '')
        views}
      if [ -n "$stale" ]; then
        echo "$stale are missing or differ from the dependencies in the mod.nix files." >&2
      fi
      ${lib.optionalString (strays != []) ''
        echo "${lib.concatMapStringsSep ", " (m: "${m.dir}/view.toml") strays} are in modules without workspace.view." >&2
      ''}
      ${lib.optionalString (staleEnvrc != []) ''
        echo "${lib.concatMapStringsSep ", " (m: "${m.dir}/.envrc") staleEnvrc} are missing or differ from the one that loads .workspace/envrc.sh." >&2
      ''}
      ${lib.optionalString (strayEnvrc != []) ''
        echo "${lib.concatMapStringsSep ", " (m: "${m.dir}/.envrc") strayEnvrc} are in modules without workspace.direnv." >&2
      ''}
      if [ -n "$stale" ] || ${lib.boolToString (strays != [] || staleEnvrc != [] || strayEnvrc != [])}; then
        echo "Run tupids repair in the dev shell." >&2
        exit 1
      fi
      touch $out
    '';
}
