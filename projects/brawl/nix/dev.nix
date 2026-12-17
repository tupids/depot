# `brawl-dev` runs the server and the panel from the working tree, and builds each again when
# its sources change. The processes build with cargo, wasm-bindgen, stylance and bun, and nix
# builds none of it.
{
  process-compose-flake,
  pkgs,
  # The folder of brawl in its repository.
  dir,
  # The cargo-nix workspace.
  cargo,
  # The Rust release, with every component and target of rust-toolchain.toml.
  rust,
  panel,
}: let
  inherit (pkgs) lib;
  inherit (cargo) data;

  step = name: text: pkgs.writeShellApplication {inherit name text;};

  out = name: "$DEV_ROOT/dist/${name}";

  # Folders that builds write into and that sit inside watched source folders. They are
  # excluded so that a build does not retrigger itself.
  written = [
    "generated"
    "**/generated/**"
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

  # Copies only if `from` and `to` differ, so that an unchanged output does not restart
  # whatever watches it. A file is removed before it is copied because a running binary cannot
  # be overwritten in place. rsync renames each file of a folder into place and deletes stale
  # ones last, so a watcher such as rspack's never sees one missing or half written.
  publish = from: to: ''
    if ! ${pkgs.diffutils}/bin/diff -rq "${from}" "${to}" > /dev/null 2>&1; then
      if [ -d "${from}" ]; then
        mkdir -p "${to}"
        ${pkgs.rsync}/bin/rsync -r --ignore-times --delete-delay "${from}"/ "${to}"/
      else
        mkdir -p "$(dirname "${to}")"
        rm -f "${to}"
        cp "${from}" "${to}"
      fi
    fi
  '';

  built = name: {
    command,
    from,
    to,
    # The folders and files the build reads, relative to brawl's folder. It runs again when
    # one changes.
    sources,
  }: {
    "${name}-build" = {
      command = step "${name}-build" ''
        ${command}
        ${publish from to}
      '';

      # A run of saves, as a search and replace or an agent's edits make, is one restart.
      # process-compose stops watching a process for good once it restarts 10 times in a
      # minute, taking it for one that triggers itself.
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

  # The paths a build of one member reads: the member, the members it depends on, and the
  # files every cargo build reads. dev-dependencies are left out because only the tests need
  # them.
  watched = name:
    ["Cargo.toml" "Cargo.lock"]
    ++ map (item: data.packages.${item.key}.source.path) (
      builtins.genericClosure {
        startSet = [{key = data.members.${name};}];
        operator = item:
          map (dependency: {key = dependency.package;}) (
            lib.filter (
              dependency:
                (dependency.kind or null) != "dev" && data.packages.${dependency.package}.source.type == "path"
            )
            data.packages.${item.key}.dependencies
          );
      }
    );

  # Each dev build has a target folder of its own under target/dev. A build here runs with
  # other programs on its path than the editor's and the shell's cargo, and cargo builds
  # crates again when that changes, so sharing `target` would rebuild them on every switch.
  # It also keeps the two builds from waiting on each other for cargo's lock.
  started.condition = "process_started";
  completed.condition = "process_completed_successfully";

  # Override one with <NAME>_PORT in the environment, for example PANEL_PORT for the panel.
  chosen = {
    panel = 8081;
    server = 8080;
  };

  variableOf = name: "${lib.toUpper name}_PORT";

  # Commands interpolate `${ports.panel}` so that a misspelt name fails evaluation. A misspelt
  # "$PANEL_PORT" in a script would silently expand to nothing.
  ports = lib.mapAttrs (name: _: "$" + variableOf name) chosen;

  helpers = {inherit step built out linked watched started completed ports;};

  # What the server needs to start. .dev/config.toml goes over it, for the GitHub App of
  # whoever runs this.
  defaults = pkgs.writeText "brawl-dev.toml" ''
    [forge.github]
    webhook_secret = "dev"
    client_id = "dev"
    client_secret = "dev"

    [service.db]
    url = "sqlite:.dev/brawl.db?mode=rwc"
  '';

  server = let
    binary = "${out "server"}/brawl-server";
    settings = "--config ${defaults} --config .dev/config.toml";
  in
    built "server" {
      command = "cargo build --target-dir target/dev/server -p brawl-server";
      from = "target/dev/server/debug/brawl-server";
      to = binary;
      sources = watched "brawl-server";
    }
    // {
      # watchexec starts the server again when `server-build` leaves a new binary. The page is
      # opened at the panel's port, which is what the server takes its own address to be.
      server = {
        command = step "server" ''
          mkdir -p .dev
          touch .dev/config.toml
          export BRAWL_PUBLIC_URL="http://localhost:${ports.panel}"
          exec watchexec --restart --no-vcs-ignore --debounce 500ms --watch "${binary}" \
            --stop-signal SIGTERM \
            -- "${binary} migrate ${settings} && exec ${binary} serve ${settings} --listen 127.0.0.1:${ports.server}"
        '';

        depends_on.server-build = completed;
      };
    };

  processes = server // panel.dev helpers;

  tools =
    panel.tools
    ++ [rust pkgs.watchexec pkgs.git]
    # On macOS the linker comes from Xcode.
    ++ lib.optional pkgs.stdenv.hostPlatform.isLinux pkgs.stdenv.cc;

  # Sets up what the dev shell would, so that the processes also work outside it.
  environment = ''
    cd "$(git rev-parse --show-toplevel)"/${lib.escapeShellArg dir}
    # The server refuses a `BRAWL_` variable it does not know, so this one has another name.
    export DEV_ROOT="$PWD"
    export PATH=${lib.makeBinPath tools}:$PATH
    ${lib.concatStrings (
      lib.mapAttrsToList (name: port: ''
        export ${variableOf name}="''${${variableOf name}:-${toString port}}"
      '')
      chosen
    )}
  '';
in
  (import "${process-compose-flake}/nix/lib.nix" {inherit pkgs;}).makeProcessCompose {
    name = "brawl-dev";

    modules = [
      {
        # process-compose has `watch`, but process-compose-flake does not declare an option
        # for it yet.
        defaults.processSettings.options.watch = lib.mkOption {
          type = lib.types.nullOr lib.types.attrs;
          default = null;
        };

        settings = {
          inherit processes;
          is_strict = true;
        };

        # process-compose's own HTTP API is not used, and its default port is a common one.
        cli.environment.PC_NO_SERVER = true;

        cli.preHook = environment;
      }
    ];
  }
