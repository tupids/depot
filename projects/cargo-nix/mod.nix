{
  location = "projects/cargo-nix";
  workspace = {};

  outputs = {
    rust-overlay,
    mkDprint,
    lib,
    systems,
    pkgsFor,
    eachSystem,
    ...
  } @ pins: let
    builds = lib.genAttrs systems (system:
      import ./nix/build.nix {
        pkgs = pkgsFor.${system};
        inherit rust-overlay;
      });
  in
    {
      # The generator is built for each of the flake's systems, so a workspace on any of them runs
      # one built for it.
      lib = import ./nix/lib.nix {
        inherit lib;
        tools = lib.mapAttrs (_: build: build.tool.package.bins) builds;
      };
    }
    // eachSystem ({
      system,
      pkgs,
      workspaceShell,
      ...
    }: let
      build = builds.${system};
      inherit (build) rust tool;
      cargo-nix = build.lib;

      dprint = import ./nix/dprint.nix {inherit pkgs mkDprint pins rust;};
      targetTable = import ./nix/toolchain/target-table.nix {inherit pkgs;};
    in {
      inherit (build) packages;

      formatter = dprint.fmt;

      buildJobs =
        {
          inherit (build.packages) default generate;
        }
        // lib.optionalAttrs (system == "x86_64-linux") {
          inherit (build.packages) docs;
        };

      # nix/toolchain/targets.nix as nixpkgs' rustc prints it today, which update-targets copies.
      # Reading it runs rustc for every triple, so it is not a package.
      legacyPackages.targets = targetTable.file;

      # Omicron is a large real workspace for testing at scale, described in
      # tests/omicron/README.md. Building it compiles thousands of derivations, so it is not one of
      # the checks.
      legacyPackages.omicron = let
        src = import ./tests/omicron/source.nix;
        cargo = import ./tests/omicron/workspace.nix {inherit pkgs cargo-nix rust-overlay;};
      in {
        inherit cargo;
        build = cargo.build {workspace = true;};
        check = cargo.check {workspace = true;};
        clippy = cargo.clippy {
          workspace = true;
          config = "${src}/clippy.toml";
        };
        is-current = cargo.cargoNixCheck;
        deterministic = cargo.checkDeterministic {workspace = true;};
      };

      checks =
        import ./tests {inherit pkgs cargo-nix rust-overlay;}
        // {
          inherit (tool) clippy tests doc is-current;

          dprint = dprint.check;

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
          dprint.fmt
          pkgs.just
          pkgs.jq
          pkgs.miniserve
          pkgs.nix-output-monitor
          targetTable.update-targets
          (import ./nix/generate-all.nix {inherit pkgs;})
        ];
      };
    });
}
