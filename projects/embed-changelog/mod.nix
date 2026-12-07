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
    perSystem = {
      config,
      pkgs,
      workspace',
      workspaceShell,
      ...
    }: let
      # rust-overlay's toolchains are the upstream builds. The overlay is laid over `pkgs` alone,
      # since `pkgs.extend` would evaluate a second nixpkgs.
      rust = (pkgs.lib.fix (final: import inputs.rust-overlay (pkgs // final) pkgs)).rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;

      cargo = workspace.cargo-nix.lib.fromCargoLock {
        imports = [workspace.cargo-sync-readme2.lib.cargoNixModule];
        inherit src;
        cargoNix = ./Cargo.nix;
        toolchain = {
          inherit pkgs;
          rustc = rust;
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
        path = [rust];
      };
    in {
      packages.default = cargo.build {};
      buildJobs.default = cargo.build {};

      checks = {
        clippy = cargo.clippy {allTargets = true;};
        tests = cargo.test {};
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
          rust
          dprint
          workspace'.cargo-nix.packages.generate
        ];
      };
    };
  };
}
