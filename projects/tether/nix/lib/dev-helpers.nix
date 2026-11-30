{pkgs}: let
  step = name: text: pkgs.writeShellApplication {inherit name text;};

  out = name: "$GIT_ROOT/dist/${name}";

  # Folders that builds write into and that sit inside watched source
  # folders. They are excluded so that a build does not retrigger itself.
  written = [
    "generated"
    "**/generated/**"
    "dist"
    "**/dist/**"
    "node_modules"
    "**/node_modules/**"
  ];

  linked = to: name: ''
    if [ "$(readlink ${name} 2> /dev/null)" != "${to}" ]; then
      rm -rf ${name}
      mkdir -p "$(dirname ${name})"
      ln -s "${to}" ${name}
    fi
  '';

  # Copies only if `from` and `to` differ, so that an unchanged output does
  # not restart whatever watches it. A file is removed before it is copied
  # because a running binary cannot be overwritten in place. rsync renames
  # each file of a folder into place and deletes stale ones last, so a watcher
  # such as rspack's never sees one missing or half written.
  publish = from: to: ''
    if ! ${pkgs.diffutils}/bin/diff -rq "${from}" "${to}" > /dev/null 2>&1; then
      if [ -d "${from}" ]; then
        mkdir -p "${to}"
        ${pkgs.rsync}/bin/rsync -r --ignore-times --delete-delay "${from}"/ "${to}"/
      else
        mkdir -p "${dirOf to}"
        rm -f "${to}"
        cp "${from}" "${to}"
      fi
    fi
  '';

  built = name: {
    command,
    from,
    to,
    # The folders and files the build reads, relative to the repository
    # root. It runs again when one changes.
    sources,
  }: {
    "${name}-build" = {
      command = step "${name}-build" ''
        ${command}
        ${publish from to}
      '';

      # A run of saves, as a search and replace or an agent's edits make, is
      # one restart. process-compose stops watching a process for good once
      # it restarts 10 times in a minute, taking it for one that triggers
      # itself.
      watch = {
        paths =
          map (path: {
            inherit path;
            exclude = written;
          })
          sources;
        debounce = "2s";
      };
    };
  };

  started.condition = "process_started";
  completed.condition = "process_completed_successfully";
in {
  inherit
    step
    out
    linked
    publish
    built
    started
    completed
    ;
}
