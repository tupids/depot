{
  workspace.depends = ["projects/cargo-nix"];

  module = {
    inputs,
    lib,
    config,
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
      workspaceShell,
      ...
    }: let
      cargo = workspace.cargo-nix.lib.fromCargoLock {
        inherit src;
        cargoNix = ./Cargo.nix;
        # The command embeds the nix library with `include_str!`.
        crates.brawl-cli.bin.brawl.src = ./crates/brawl-cli/nix;
        # octocrab's build script reads its own manifest with `cargo metadata`.
        crates.octocrab.buildScript.run.nativeBuildInputs = [pkgs.cargo];
        # The server's tests read webhook payloads with `include_str!`.
        crates.brawl-server.test.server.src = ./crates/brawl-server/tests;
        toolchain = {
          inherit pkgs;
          rustToolchain = ./rust-toolchain.toml;
        };
      };
      # Every component rust-toolchain.toml lists, for the dev shell.
      rust =
        (workspace.cargo-nix.lib.rustToolchain {
          inherit pkgs;
          toolchain = ./rust-toolchain.toml;
        }).full;
      # The nix library as `brawl plan` writes it, for the tests.
      library = pkgs.runCommand "brawl-nix" {} ''
        ${config.packages.default}/bin/brawl library $out
      '';
      # What the nix expression `body` gives, built by a nix that runs inside the build. The
      # library is a build, and importing it during evaluation would be import from derivation,
      # which the depot turns off. `recursive-nix` lets a build run nix against the machine's
      # store. In `body`, `pkgs` is nixpkgs, `plan` is the library and `tests` is the folder of
      # its tests.
      inBuild = name: body:
        pkgs.runCommand name {
          nativeBuildInputs = [pkgs.nix];
          requiredSystemFeatures = ["recursive-nix"];
        } ''
          export HOME=$TMPDIR
          built=$(nix --extra-experimental-features nix-command build --impure --no-link --print-out-paths \
            --option allow-import-from-derivation true --file ${pkgs.writeText "${name}.nix" ''
            let
              pkgs = import (builtins.storePath "${pkgs.path}") {system = "${pkgs.stdenv.hostPlatform.system}";};
              plan = import (builtins.storePath "${library}" + "/plan.nix");
              # The crate's folder, so a test reads where a part was written as `tests/nix/<file>`.
              tests = builtins.storePath "${./crates/brawl-cli}" + "/tests/nix";
            in
              ${body}
          ''})
          cp -r "$built" $out
        '';
    in {
      packages = {
        # The nix library is built into the command.
        default = cargo.build {package = "brawl-cli";};
        server = cargo.build {package = "brawl-server";};
        docs = import ./docs {inherit pkgs;};
      };

      buildJobs = {inherit (config.packages) default server docs;};

      devShells.default = pkgs.mkShell {
        inputsFrom = [workspaceShell];
        packages = [
          rust
          # The server's tests start a PostgreSQL and a MySQL of their own.
          pkgs.postgresql
          pkgs.mysql84
        ];
      };

      checks = {
        # The tests of the nix library.
        tests = inBuild "brawl-tests" ''
          let
            results = import tests {
              inherit plan;
              inherit (pkgs) hello;
            };
            failed = builtins.attrNames (pkgs.lib.filterAttrs (_: holds: !holds) results);
          in
            if failed == []
            then pkgs.emptyFile
            else throw "brawl: these tests fail: ''${toString failed}"
        '';
        nextest = cargo.nextest {
          workspace = true;
          run = {
            # The server's tests start a PostgreSQL and a MySQL of their own.
            nativeBuildInputs = [pkgs.postgresql pkgs.mysql84];
            # The GitHub client reads the machine's CA certificates when it is made, and a
            # build has none.
            env.SSL_CERT_FILE = "${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt";
          };
        };
        clippy = cargo.clippy {
          workspace = true;
          allTargets = true;
        };
        cargo-nix = cargo.cargoNixCheck;
        # A plan the nix library writes is one `brawl` reads.
        sample = pkgs.runCommand "brawl-sample" {} ''
          ${config.packages.default}/bin/brawl lower ${inBuild "brawl-sample.json" ''
            pkgs.writeText "plan.json" (builtins.toJSON (import (tests + "/fixtures.nix") {
              inherit plan;
              inherit (pkgs) hello;
            }).sample)
          ''}
          touch $out
        '';
      };

      formatter = mkDprint {
        inherit pkgs;
        plugins = [
          pkgs.dprint-plugins.dprint-plugin-markdown
          pkgs.dprint-plugins.dprint-plugin-toml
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
          deadnix = {
            enable = true;
            # The engine reads the names a function asks for, as in `{ event }:` and
            # `{ args }:`, so a name the body never uses still decides what it is called with.
            settings.noLambdaPatternNames = true;
            # cargo-nix writes this file.
            excludes = ["Cargo\\.nix$"];
          };
        };
      };
    };
  };
}
