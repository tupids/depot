# The files `tupids repair` writes into a project's folder, and the check that they are current.
{
  lib,
  members,
  # True for a module with a default dev shell.
  hasShell,
}: let
  inherit (members) views tree;

  # josh mounts a single file only at its own path, written `::<path>`. The docs line has to come
  # before `::.workspace/`. On a push josh gives a file to the first line that covers its path, so
  # in the other order an edit to the docs lands in `.workspace/docs/` of the monorepo.
  josh = m:
    lib.concatStrings (
      ["::flake.nix\n" "::flake.lock\n" ".workspace/docs = :/docs\n" "::.workspace/\n"]
      ++ map (d: ".modules/${d.name} = :/${d.location}\n") (lib.sort (a: b: a.name < b.name) (members.needs m))
    );

  # On a push from a view josh rewrites workspace.josh as its leading comments and then the lines in
  # its own form, which groups and reorders them. The file is generated in that form so that a push
  # leaves it alone. `josh-filter -p` only runs inside a repository that has a commit. The comment
  # is the project's location, which .workspace/members.nix reads in the view.
  joshBuilt = pkgs: m:
    pkgs.runCommand "workspace.josh" {nativeBuildInputs = [pkgs.git pkgs.josh];} ''
      git init --quiet
      git -c user.name=nix -c user.email=nix@localhost commit --quiet --allow-empty --message empty
      echo ${lib.escapeShellArg "# ${m.location}"} > $out
      josh-filter -p --file ${pkgs.writeText "workspace.josh.in" (josh m)} >> $out
    '';

  # The file is read in place. Interpolating the folder would copy it to the store.
  joshFile = m: m.folder + "/workspace.josh";
  isView = m: lib.any (view: view.location == m.location) views;
  strays = lib.filter (m: !(isView m) && builtins.pathExists (joshFile m)) tree;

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
        install -m644 ${joshBuilt pkgs m} "$top/${m.dir}/workspace.josh"
      '')
      views}
    ${lib.concatMapStrings (m: ''
        rm "$top/${m.dir}/workspace.josh"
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
          cmp --silent ${joshBuilt pkgs m} ${
            if builtins.pathExists (joshFile m)
            then joshFile m
            else "/dev/null"
          } || stale="''${stale:+$stale, }${m.dir}/workspace.josh"
        '')
        views}
      if [ -n "$stale" ]; then
        echo "$stale are missing or differ from the dependencies in the mod.nix files." >&2
      fi
      ${lib.optionalString (strays != []) ''
        echo "${lib.concatMapStringsSep ", " (m: "${m.dir}/workspace.josh") strays} are in modules without workspace.josh." >&2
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
