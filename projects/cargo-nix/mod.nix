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

      # What the nix expression `body` gives, built by a nix that runs inside the build. These
      # checks build something during evaluation on purpose, which is import from derivation, and
      # the depot turns that off. `recursive-nix` lets a build run nix against the machine's
      # store. In `body`, `pkgs` is nixpkgs, `src` is cargo-nix's folder and `build` is what
      # nix/build.nix makes of them, as this file makes it.
      inBuild = name: body:
        pkgs.runCommand name {
          nativeBuildInputs = [pkgs.nix];
          requiredSystemFeatures = ["recursive-nix"];
        } ''
          export HOME=$TMPDIR
          built=$(nix --extra-experimental-features nix-command build --impure --no-link --print-out-paths \
            --option allow-import-from-derivation true --file ${pkgs.writeText "${name}.nix" ''
            let
              pkgs = import (builtins.storePath "${inputs.nixpkgs}") {system = "${system}";};
              src = builtins.storePath "${src}";
              build = import (src + "/nix/build.nix") {
                inherit pkgs;
                rust-overlay = builtins.storePath "${inputs.rust-overlay}";
                advisory-db = builtins.storePath "${inputs.advisory-db}";
              };
            in
              ${body}
          ''})
          cp -r "$built" $out
        '';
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
          inBuild = check: inBuild check ''(import (src + "/tests") {inherit pkgs; cargo-nix = build.lib;})."${check}"'';
        }
        // {
          inherit (tool) clippy tests doc is-current;

          cfg-table-is-current = inBuild "cfg-table-is-current" ''
            (import (src + "/nix/toolchain/target-table.nix") {
              inherit pkgs;
              dir = ${builtins.toJSON dir};
            }).isCurrent build.tool.package.bins.cargo-nix-diff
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
