{
  workspace = {};
  direnv = true;

  members = [./tests/omicron];

  module = {
    inputs,
    lib,
    config,
    withSystem,
    mkDprint,
    mkDprintHook,
    mkGitHooks,
    src,
    dir,
    ...
  }: let
    builds = lib.genAttrs config.systems (system:
      import ./nix/build.nix {
        pkgs = withSystem system ({pkgs, ...}: pkgs);
        inherit (inputs) rust-overlay advisory-db;
      });
  in {
    # The generator is built for each of the flake's systems, so a workspace on any of them runs
    # one built for it.
    flake.lib = import ./nix/lib.nix {
      inherit lib;
      tools = lib.mapAttrs (_: build: build.tool.package.bins) builds;
      manifests = "${inputs.rust-overlay}/manifests";
      advisoryDb = inputs.advisory-db;
    };

    perSystem = {
      system,
      pkgs,
      workspaceShell,
      ...
    }: let
      build = builds.${system};
      inherit (build) rust tool;
      cargo-nix = build.lib;

      dprint = import ./nix/dprint.nix {
        inherit pkgs mkDprint rust;
        pins = inputs;
      };
      targetTable = import ./nix/toolchain/target-table.nix {inherit pkgs dir;};
    in {
      # `targets` is nix/toolchain/targets.nix as nixpkgs' rustc prints it today, which
      # update-targets copies. Building it runs rustc for every triple.
      packages = build.packages // {targets = targetTable.file;};

      formatter = dprint;
      gitHooks = mkGitHooks {
        inherit pkgs src;
        hooks = {
          dprint = mkDprintHook dprint;
          # statix.toml holds its settings.
          statix.enable = true;
          deadnix = {
            enable = true;
            # cargo-nix writes these files.
            excludes = ["Cargo[^/]*\\.nix$"];
            # The files of nix/lib.nix are all called with the same arguments, used or not.
            settings.noLambdaPatternNames = true;
          };
          # nil reports unused bindings that deadnix misses, such as one whose name an
          # `inherit (x) name;` repeats.
          nil = {
            enable = true;
            settings.denyWarnings = true;
            excludes = ["Cargo[^/]*\\.nix$"];
          };
        };
      };

      buildJobs =
        {
          inherit (build.packages) default generate;
        }
        // lib.optionalAttrs (system == "x86_64-linux") {
          inherit (build.packages) docs;
        };

      checks =
        import ./tests {
          inherit pkgs cargo-nix;
        }
        // {
          inherit (tool) clippy tests doc is-current;

          # cargo-nix-diff compares nix/toolchain/targets.nix with what nixpkgs' rustc prints today
          # by meaning, so formatting does not count.
          cfg-table-is-current = pkgs.runCommand "cfg-table-is-current" {nativeBuildInputs = [pkgs.nix];} ''
            if ! ${tool.package.bins.cargo-nix-diff}/bin/cargo-nix-diff ${./nix/toolchain/targets.nix} ${targetTable.file}; then
              echo "nix/toolchain/targets.nix is out of date. Run update-targets in the dev shell." >&2
              exit 1
            fi

            touch $out
          '';
        };

      devShells.default = pkgs.mkShell {
        inputsFrom = [workspaceShell];
        packages = [
          rust
          dprint
          pkgs.just
          pkgs.jq
          pkgs.miniserve
          pkgs.nix-output-monitor
          targetTable.update-targets
          (import ./nix/generate-all.nix {inherit pkgs dir;})
        ];
      };
    };
  };
}
