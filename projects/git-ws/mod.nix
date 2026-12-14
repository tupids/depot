{
  workspace.depends = ["projects/cargo-nix"];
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
      # build sandbox's user has no shell to run git in, so tests/workspace/ssh.rs skips itself.
      # `script` of util-linux gives the test of the `Go on?` question a terminal.
      ssh-keygen = pkgs.runCommand "ssh-keygen" {} ''
        mkdir -p $out/bin
        ln -s ${pkgs.openssh}/bin/ssh-keygen $out/bin/
      '';
    in {
      packages = {
        # Git answers `git ws --help` with `man git-ws`, and the shells look for the completions
        # of git-ws, so both have to be files in the package.
        default = (cargo.build {package = "git-ws";}).overrideAttrs (previous: {
          nativeBuildInputs = (previous.nativeBuildInputs or []) ++ [pkgs.installShellFiles];
          buildCommand =
            previous.buildCommand
            + ''
              $out/bin/git-ws man > git-ws.1
              installManPage git-ws.1
              installShellCompletion --cmd git-ws \
                --bash <($out/bin/git-ws completions bash) \
                --fish <($out/bin/git-ws completions fish) \
                --zsh <($out/bin/git-ws completions zsh)
            '';
        });
        # Runs on any Linux of this architecture, with or without nix. The release is this build.
        static = cargo.toolchain.static.build {package = "git-ws";};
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
        # Compiled for coverage, so that brawl can read `tests.coverage`.
        tests = (cargo.extend {coverage = true;}).nextest {
          workspace = true;
          run.nativeBuildInputs = [pkgs.git ssh-keygen pkgs.util-linux];
        };
        tests-static = cargo.toolchain.static.nextest {
          workspace = true;
          run.nativeBuildInputs = [pkgs.git ssh-keygen pkgs.util-linux];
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

  # Stand-in rules, to see what brawl makes of the project.
  brawl = {
    self,
    systems,
    lib,
    types,
    github,
    ...
  }: {
    coverage = {
      # The tests run on every system, and each run has a report.
      reports.unit = map (system: "${self.checks.${system}.tests.coverage}/lcov.info") systems;
    };

    # By hand: a GitHub release with the static build.
    jobs.release = {
      on.dispatch.fields.version = {
        type = types.string;
        pattern = "[0-9]+\\.[0-9]+\\.[0-9]+";
      };

      steps = {
        event,
        secrets,
      }: {
        publish = github.release {
          inherit (event) repo;
          tag = "git-ws-v${event.version}";
          artifacts = lib.listToAttrs (map (system: lib.nameValuePair "git-ws-${system}" self.packages.${system}.static) systems);
          token = secrets.ghToken {contents = "write";};
        };
      };
    };
  };
}
