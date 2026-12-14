{
  workspace.depends = [
    "projects/cargo-nix"
    "projects/cargo-sync-readme2"
    "projects/embed-changelog"
    "projects/openapiv3_1"
  ];
  direnv = true;

  module = {
    inputs,
    workspace,
    mkDprint,
    mkDprintHook,
    mkGitHooks,
    src,
    ...
  }: {
    perSystem = {
      config,
      pkgs,
      workspace',
      workspaceShell,
      ...
    }: let
      # The official Rust builds, cut by cargo-nix to what each use needs.
      rust = workspace.cargo-nix.lib.rustToolchain {
        inherit pkgs;
        toolchain = ./rust-toolchain.toml;
      };

      inherit (pkgs) lib;
      # The members that are published, each with a README that cargo-sync-readme2 writes.
      published = ["tinc" "tinc-build" "tinc-cel" "tinc-proc-macro"];

      cargo = workspace.cargo-nix.lib.fromCargoLock {
        imports = [workspace.cargo-sync-readme2.lib.cargoNixModule];
        inherit src;
        cargoNix = ./Cargo.nix;
        crates = {
          # Cargo.lock has the crates.io releases, and the builds use the depot's copies of them.
          # cargo-nix refuses a copy whose version is not the one Cargo.lock has.
          openapiv3_1.src = workspace.openapiv3_1.lib.src;
          embed-changelog.src = workspace.embed-changelog.lib.src;

          # The `changelog` module embeds CHANGELOG.md, and the docs show the annotations.
          tinc.lib.src = lib.fileset.unions [./crates/tinc/CHANGELOG.md ./crates/tinc/annotations.proto];
          # Its annotations.proto links to tinc's, so its files are laid out as in the workspace
          # with tinc's annotations.proto beside them.
          tinc-build = {
            src = lib.fileset.unions [
              (lib.fileset.fromSource (workspace.cargo-nix.lib.cleanRustSource ./crates/tinc-build))
              ./crates/tinc-build/annotations.proto
              ./crates/tinc/annotations.proto
            ];
          };

          tinc-integration-tests.buildScript.src = ./crates/tinc-integration-tests/pb;
        };
        toolchain = {
          inherit pkgs;
          rustToolchain = ./rust-toolchain.toml;
        };
      };

      dprint = mkDprint {
        inherit pkgs;
        plugins = with pkgs.dprint-plugins; [
          dprint-plugin-markdown
          dprint-plugin-toml
          inputs.dprint-plugin-alejandra
          {
            name = "dprint-plugin-exec";
            version = "0.9.0";
            zip = inputs."dprint-plugin-exec-${pkgs.stdenv.hostPlatform.system}";
          }
        ];
        path = [(rust.slice {tools = ["rustfmt"];})];
      };
    in {
      packages.default = cargo.build {};
      # The mdBook guide in docs/.
      packages.docs = import ./docs {inherit pkgs;};
      buildJobs.default = cargo.build {};

      checks =
        {
          clippy = cargo.clippy {
            workspace = true;
            allTargets = true;
            allFeatures = true;
          };
          # Compiled for coverage, so that brawl can read `tests.coverage`.
          tests = (cargo.extend {coverage = true;}).nextest {
            workspace = true;
            allFeatures = true;
            # insta otherwise asks cargo for the workspace root, and the tests run without cargo,
            # each in its package's folder alone. The snapshots are at their workspace paths here.
            run.env.INSTA_WORKSPACE_ROOT = "${lib.fileset.toSource {
              root = ./.;
              fileset = ./crates/tinc-integration-tests/src/snapshots;
            }}";
          };
          doc = cargo.doc {
            workspace = true;
            noDeps = true;
          };
          is-current = cargo.cargoNixCheck;
          book = config.packages.docs;
        }
        // lib.genAttrs' published (package: lib.nameValuePair "readme-${package}" (cargo.syncReadme {inherit package;}));

      # `tupids run sync-readme` writes each member's README.md from its crate docs.
      apps.sync-readme = {
        type = "app";
        program = lib.getExe (pkgs.writeShellApplication {
          name = "tinc-sync-readme";
          text =
            lib.concatMapStrings (package: ''
              (cd crates/${package} && ${lib.getExe config.checks."readme-${package}".sync})
            '')
            published;
        });
      };

      formatter = dprint;
      gitHooks = mkGitHooks {
        inherit pkgs src;
        hooks = {
          dprint = mkDprintHook dprint;
          deadnix = {
            enable = true;
            # cargo-nix writes this file.
            excludes = ["Cargo\\.nix$"];
          };
        };
      };

      devShells.default = pkgs.mkShell {
        inputsFrom = [workspaceShell];
        packages = [
          rust.full
          dprint
          workspace'.cargo-nix.packages.generate
        ];
      };
    };
  };

  brawl = {
    self,
    systems,
    ...
  }: {
    coverage = {
      # The tests run on every system, and each run has a report.
      reports.unit = map (system: "${self.checks.${system}.tests.coverage}/lcov.info") systems;
    };
  };
}
