# Every process is disabled by default, so `up X` starts only X and its dependencies. The processes
# build with cargo, wasm-bindgen, stylance and bun in the working tree, and nix builds none of it.
{
  process-compose-flake,
  workspace,
  system,
  pkgs,
  workspaceShell,
  tether,
  dir,
  ...
}: let
  inherit (pkgs) lib;
  inherit (tether) rust-workspace targets android;

  defaults = android.defaults android.sdk {data = ".cache";};

  variables =
    {
      # cargo-llvm-cov needs the llvm tools of the llvm rustc was built with.
      LLVM_COV = "${rust-workspace.llvmTools}/llvm-cov";
      LLVM_PROFDATA = "${rust-workspace.llvmTools}/llvm-profdata";

      RUST_SRC_PATH = rust-workspace.rustSrc;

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
      rust-workspace.rust
      workspace.cargo-nix.packages.${system}.generate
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

      # systemfd holds tetherd's socket while watchexec restarts it.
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

  # Commands interpolate `${ports.tether}` so that a misspelt name fails evaluation. A misspelt
  # "$TETHER_PORT" in a script would silently expand to nothing.
  ports = lib.mapAttrs (name: _: "$" + variableOf name) chosen;

  theme = "Catppuccin Mocha";

  helpers =
    import ./helpers.nix {inherit pkgs;}
    // {
      inherit ports defaults;
    };

  processes = lib.concatMapAttrs (_: component: component.dev helpers) tether.components;

  # Sets up what the dev shell would, so that the programs below also work
  # outside it. On macOS the linker comes from Xcode, so stdenv.cc is only
  # added on Linux.
  environment = ''
    cd "$(git rev-parse --show-toplevel)"/${lib.escapeShellArg dir}
    export TETHER_ROOT="$PWD"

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

  compose = (import "${process-compose-flake}/nix/lib.nix" {inherit pkgs;}).makeProcessCompose {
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

  # Runs every *-build process once, without process-compose or its watching. The *-setup processes
  # link what the builds left in dist/, so they run last.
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
      inputsFrom = [workspaceShell];
    }
  );
}
