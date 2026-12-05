{
  workspace.view = true;
  workspace.direnv = true;

  dependencies = ["projects/cargo-nix"];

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
      cargo = workspace.cargo-nix.lib.fromCargoLock {
        inherit src;
        cargoNix = ./Cargo.nix;
        toolchain = {
          inherit pkgs;
          targets.static = {
            triple = pkgs.pkgsStatic.stdenv.hostPlatform.rust.rustcTarget;
            pkgs = pkgs.pkgsStatic;
          };
        };
      };

      # The tests run git, and ssh-keygen for the signing test. sshd is left out because the
      # build sandbox's user has no shell to run git in, so tests/view/ssh.rs skips itself.
      ssh-keygen = pkgs.runCommand "ssh-keygen" {} ''
        mkdir -p $out/bin
        ln -s ${pkgs.openssh}/bin/ssh-keygen $out/bin/
      '';
    in {
      packages = {
        default = cargo.build {package = "git-view";};
        # Runs on any Linux of this architecture, with or without nix. The release is this build.
        static = cargo.toolchain.static.build {package = "git-view";};
      };

      buildJobs = {inherit (config.packages) default static;};

      formatter = mkDprint {
        inherit pkgs;
        plugins = with pkgs.dprint-plugins; [
          dprint-plugin-json
          dprint-plugin-markdown
          dprint-plugin-toml
          inputs.dprint-plugin-alejandra
          {
            name = "dprint-plugin-exec";
            version = "0.9.0";
            zip = inputs."dprint-plugin-exec-${pkgs.stdenv.hostPlatform.system}";
          }
        ];
        # The exec plugin runs rustfmt.
        path = [pkgs.rustfmt];
      };
      gitHooks = mkGitHooks {
        inherit pkgs src;
        hooks = {
          dprint = mkDprintHook config.formatter;
          # statix.toml holds its settings.
          statix.enable = true;
          deadnix = {
            enable = true;
            # cargo-nix writes this file.
            excludes = ["Cargo\\.nix$"];
          };
          # nil reports unused bindings that deadnix misses, such as one whose name an
          # `inherit (x) name;` repeats.
          nil = {
            enable = true;
            settings.denyWarnings = true;
            excludes = ["Cargo\\.nix$"];
          };
        };
      };

      checks = {
        clippy = cargo.clippy {
          workspace = true;
          allTargets = true;
        };
        cargo-nix = cargo.cargoNixCheck;
        tests = cargo.test {
          workspace = true;
          run.nativeBuildInputs = [pkgs.git ssh-keygen];
        };
        tests-static = cargo.toolchain.static.test {
          workspace = true;
          run.nativeBuildInputs = [pkgs.git ssh-keygen];
        };
      };

      devShells.default = pkgs.mkShell {
        inputsFrom = [workspaceShell];
        packages = [
          pkgs.cargo
          pkgs.rustc
          pkgs.clippy
          pkgs.rustfmt
          config.formatter
          pkgs.rust-analyzer
          pkgs.openssh
          workspace'.cargo-nix.packages.generate
        ];
      };
    };
  };
}
