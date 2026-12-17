{
  workspace.depends = ["projects/cargo-nix" "projects/cargo-sync-readme2"];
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
    # The crate's files, which another project builds in place of the crates.io release.
    flake.lib.src = src;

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

      cargo = workspace.cargo-nix.lib.fromCargoLock {
        imports = [workspace.cargo-sync-readme2.lib.cargoNixModule];
        inherit src;
        cargoNix = ./Cargo.nix;
        # The `changelog` module embeds CHANGELOG.md as the lib compiles, and
        # its insta tests compare against the snapshots.
        crates.openapiv3_1.lib.src = pkgs.lib.fileset.unions [./CHANGELOG.md ./src/snapshots];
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
      buildJobs.default = cargo.build {};

      checks = {
        clippy = cargo.clippy {
          allTargets = true;
          allFeatures = true;
        };
        # Some tests need the `debug` feature. They are compiled for coverage, so that brawl can
        # read `tests.coverage`.
        tests = (cargo.extend {coverage = true;}).nextest {
          allFeatures = true;
          # insta otherwise asks cargo for the workspace root, and the tests
          # run in the package's directory, without cargo.
          run.env.INSTA_WORKSPACE_ROOT = ".";
        };
        doc = cargo.doc {noDeps = true;};
        is-current = cargo.cargoNixCheck;
        readme = cargo.syncReadme {};
      };

      # `tupids run sync-readme` writes README.md from the crate docs.
      apps.sync-readme = {
        type = "app";
        program = pkgs.lib.getExe config.checks.readme.sync;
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
