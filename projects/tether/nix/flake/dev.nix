# The dev shell, and the processes `just dev` runs in it.
#
# Every process is disabled by default, so `up X` starts only X and its
# dependencies.
#
# nix does not build our code here. cargo, wasm-bindgen, stylance and bun
# build incrementally in the working tree. A *-build process reruns when the
# source files of its package change, and copies its output to dist/ only if
# the output changed. The process that uses the output restarts when dist/
# changes.
{inputs, ...}: {
  perSystem = {
    pkgs,
    lib,
    system,
    tether,
    ...
  }: let
    inherit (tether) workspace targets android;

    # Dev's tetherd keeps its data in .cache and runs emulators from this SDK.
    defaults = android.defaults android.sdk {data = ".cache";};

    variables =
      {
        # cargo-llvm-cov needs the llvm tools of the llvm rustc was built with.
        LLVM_COV = "${workspace.llvmTools}/llvm-cov";
        LLVM_PROFDATA = "${workspace.llvmTools}/llvm-profdata";

        RUST_SRC_PATH = workspace.rustSrc;

        # crates/web/tests pins @playwright/test in package.json to the version
        # of these browsers.
        PLAYWRIGHT_BROWSERS_PATH = "${pkgs.playwright-driver.browsers}";
        PLAYWRIGHT_SKIP_VALIDATE_HOST_REQUIREMENTS = "true";
        PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD = "1";

        RUSTC_WRAPPER = lib.getExe pkgs.sccache;
      }
      // targets.variables
      // android.protos;

    tools =
      [
        workspace.rust
        # cargo-nix-generate, which writes Cargo.nix.
        inputs.cargo-nix.packages.${system}.generate
        pkgs.cargo-nextest
        pkgs.cargo-llvm-cov
        tether.dprint
        pkgs.mergiraf
        pkgs.just
        pkgs.nixd

        # Has to be the exact wasm-bindgen version in Cargo.lock.
        tether.components.web.wasm-bindgen-cli
        pkgs.binaryen # wasm-opt
        pkgs.bun
        # Has to be the version of the stylance crate in Cargo.lock.
        pkgs.stylance-cli

        # tetherd under dev: systemfd holds its socket while watchexec restarts it.
        pkgs.watchexec
        pkgs.systemfd
        pkgs.sccache
        pkgs.wild
        pkgs.wasm-tools
        pkgs.libllvm
      ]
      # setsid keeps an emulator's X server out of tetherd's process group.
      ++ lib.optional pkgs.stdenv.hostPlatform.isLinux pkgs.util-linux;

    # Override one with <NAME>_PORT in the environment, for example TETHER_PORT
    # for tether.
    chosen = {
      tether = 5175;
      server = 5176;
      playwright = 5177;
    };

    variableOf = name: "${lib.toUpper name}_PORT";

    # Commands use `${ports.tether}` rather than a literal "$TETHER_PORT". A
    # misspelt attribute fails evaluation, while a misspelt shell variable
    # silently expands to nothing.
    ports = lib.mapAttrs (name: _: "$" + variableOf name) chosen;

    theme = "Catppuccin Mocha";

    helpers =
      import ../lib/dev-helpers.nix {inherit pkgs;}
      // {
        inherit ports defaults;
      };

    processes = lib.concatMapAttrs (_: component: component.dev helpers) tether.components;

    # Sets up what the dev shell would, so that the programs below also work
    # outside it. On macOS the linker comes from Xcode, so stdenv.cc is only
    # added on Linux.
    environment = ''
      cd "$(git rev-parse --show-toplevel)"
      export GIT_ROOT="$PWD"

      export PATH=${
        lib.makeBinPath (
          tools ++ [pkgs.git] ++ lib.optional pkgs.stdenv.hostPlatform.isLinux pkgs.stdenv.cc
        )
      }:$PATH
      ${lib.concatStrings (
        lib.mapAttrsToList (name: value: ''
          export ${name}=${lib.escapeShellArg value}
        '')
        variables
      )}
      ${lib.concatStrings (
        lib.mapAttrsToList (name: port: ''
          export ${variableOf name}="''${${variableOf name}:-${toString port}}"
        '')
        chosen
      )}
    '';

    compose = (import inputs.process-compose-flake.lib {inherit pkgs;}).makeProcessCompose {
      name = "tether-dev-compose";

      modules = [
        {
          defaults.processSettings = {
            # process-compose has `watch`, but process-compose-flake does not
            # declare an option for it yet.
            options.watch = lib.mkOption {
              type = lib.types.nullOr lib.types.attrs;
              default = null;
            };

            config.disabled = lib.mkDefault true;
          };

          settings = {
            inherit processes;
            is_strict = true;
          };

          # process-compose's own HTTP API is not used, and its default port is a
          # common one.
          cli.environment.PC_NO_SERVER = true;

          # Without this the TUI lists every process, and most are disabled.
          cli.environment.PC_HIDE_DISABLED_PROC = true;

          cli.preHook = ''
            ${environment}
            # Other subcommands reject --theme.
            if [ "''${1:-up}" = up ]; then
              set -- "$@" --theme ${lib.escapeShellArg theme}
            fi
          '';
        }
      ];
    };

    # Runs every *-build process once and then every *-setup process, in the
    # working tree, without process-compose or its watching. The setups link what
    # the builds left in dist/, so they come last.
    build = let
      run = suffix:
        lib.concatStrings (
          lib.mapAttrsToList (name: process: ''
            echo "==> ${name}" >&2
            ${lib.getExe process.command}
          '') (lib.filterAttrs (name: _: lib.hasSuffix suffix name) processes)
        );
    in
      pkgs.writeShellScriptBin "tether-dev-build" ''
        set -euo pipefail
        ${environment}
        ${run "-build"}
        ${run "-setup"}
      '';

    dev = pkgs.symlinkJoin {
      name = "tether-dev";
      paths = [compose build];
      meta.mainProgram = "tether-dev-compose";
    };
  in {
    packages = {inherit dev;};

    devShells.default = pkgs.mkShell (
      variables
      // {
        # With `tether-dev-compose` on the path, starting it does not evaluate the
        # flake. `nix run .#dev` does on every start, which takes a few seconds.
        nativeBuildInputs = tools ++ [dev];

        # git reads merge drivers only from its config, which cannot be
        # committed. dev's builds write under GIT_ROOT (nix/lib/dev-helpers.nix).
        shellHook = ''
          export GIT_ROOT=$(git rev-parse --show-toplevel)
          git config merge.mergiraf.name mergiraf
          git config merge.mergiraf.driver 'mergiraf merge --git %O %A %B -s %S -x %X -y %Y -p %P -l %L'
          mkdir -p "$(git rev-parse --git-common-dir)/info"
          mergiraf languages --gitattributes > "$(git rev-parse --git-common-dir)/info/attributes"

          mkdir -p "$GIT_ROOT/.cache"
          touch "$GIT_ROOT/.cache/config.toml"
          ln -sfn ${defaults} "$GIT_ROOT/.cache/defaults.toml"
        '';
      }
    );
  };
}
