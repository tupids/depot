{
  description = "Builds a cargo workspace with one Nix derivation per rustc invocation";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

    # The development shell uses this to honour rust-toolchain.toml, and the
    # tests build with it as well as with nixpkgs' rustc.
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = {
    self,
    nixpkgs,
    rust-overlay,
  }: let
    inherit (nixpkgs) lib;
    cargo-nix = import ./nix/lib.nix {inherit lib;};
    forAllSystems = function:
      lib.genAttrs [
        "x86_64-linux"
        "aarch64-linux"
        "x86_64-darwin"
        "aarch64-darwin"
      ] (system: function nixpkgs.legacyPackages.${system});

    # The generator with its checks and docs, from cargo-nix/default.nix.
    toolFor = pkgs:
      import ./cargo-nix {
        inherit cargo-nix;
        toolchain = {inherit pkgs;};
      };

    # The toolchain rust-toolchain.toml names, for the dev shell and rustfmt.
    rustFor = pkgs: (pkgs.extend rust-overlay.overlays.default).rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;

    dprintFor = pkgs:
      import ./nix/dprint.nix {
        inherit pkgs;
        rustfmt = rustFor pkgs;
      };

    # The generator with the cargo it runs, and what it hashes each git
    # repository with from cargo's checkout: git, tar and nix-hash.
    generateFor = pkgs:
      pkgs.writeShellApplication {
        name = "cargo-nix-generate";
        runtimeInputs = [
          (toolFor pkgs).package.bins.cargo-nix
          pkgs.cargo
          pkgs.rustc
          pkgs.git
          pkgs.gnutar
          pkgs.nix
        ];
        text = ''exec cargo-nix "$@"'';
      };
  in {
    lib = cargo-nix;

    packages = forAllSystems (pkgs: {
      default = (toolFor pkgs).package;
      generate = generateFor pkgs;
      docs = import ./docs {inherit pkgs;};
    });

    # Omicron, a large real workspace, for testing at scale. Building it compiles
    # thousands of derivations, so it is never one of the checks.
    # tests/omicron/README.md has more.
    legacyPackages = forAllSystems (pkgs: {
      omicron = let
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
    });

    checks = forAllSystems (
      pkgs: let
        tool = toolFor pkgs;
      in
        import ./tests {inherit pkgs cargo-nix rust-overlay;}
        // {
          cargo-nix-clippy = tool.clippy;
          cargo-nix-tests = tool.tests;
          cargo-nix-doc = tool.doc;
          cargo-nix-is-current = tool.is-current;

          # nix/toolchain/targets.nix is what nixpkgs' rustc prints today, by
          # meaning, so formatting does not count.
          cfg-table-is-current = pkgs.runCommand "cfg-table-is-current" {nativeBuildInputs = [pkgs.nix];} ''
            if ! ${tool.package.bins.cargo-nix-diff}/bin/cargo-nix-diff ${./nix/toolchain/targets.nix} ${(import ./nix/toolchain/target-table.nix {inherit pkgs;}).file}; then
              echo "nix/toolchain/targets.nix is out of date. Run update-targets in the dev shell." >&2
              exit 1
            fi

            touch $out
          '';
        }
    );

    # `nix fmt`: every file, through dprint and the plugins nix/dprint.nix pins.
    formatter = forAllSystems (
      pkgs:
        pkgs.writeShellScriptBin "fmt" ''
          exec ${lib.getExe (dprintFor pkgs)} fmt "$@"
        ''
    );

    devShells = forAllSystems (pkgs: {
      default = pkgs.mkShell {
        packages = [
          (rustFor pkgs)
          (dprintFor pkgs)
          pkgs.just
          pkgs.jq
          pkgs.miniserve
          pkgs.nix-output-monitor
          (import ./nix/toolchain/target-table.nix {inherit pkgs;}).update-targets

          # Regenerates the Cargo.nix of the generator and of every test
          # case with the generator in this checkout, from anywhere in the
          # repository. `generate-all --check` only checks them.
          (pkgs.writeShellApplication {
            name = "generate-all";
            runtimeInputs = [
              pkgs.git
              pkgs.alejandra
              pkgs.gnutar
              pkgs.nix
            ];
            text = ''
              root=$(git rev-parse --show-toplevel)
              cargo build --quiet --manifest-path "$root/cargo-nix/Cargo.toml"
              find "$root/cargo-nix" "$root/tests/cases" -name Cargo.lock -not -path '*/target/*' -print0 |
                while IFS= read -r -d "" lock; do
                  "$root/cargo-nix/target/debug/cargo-nix" --manifest-path "$(dirname "$lock")/Cargo.toml" --formatter "alejandra --quiet" "$@"
                done

              # The build-std case's Cargo.nix of nixpkgs' rust-src. Its manifest
              # uses a cargo feature stable cargo only reads when bootstrapping.
              RUSTC_BOOTSTRAP=1 "$root/cargo-nix/target/debug/cargo-nix" --manifest-path ${pkgs.rustPlatform.rustLibSrc}/Cargo.toml \
                --output "$root/tests/cases/build-std/Cargo.rust-src.nix" --formatter "alejandra --quiet" "$@"

              # Omicron, at the revision tests/omicron/source.nix pins.
              "$root/cargo-nix/target/debug/cargo-nix" --manifest-path ${import ./tests/omicron/source.nix}/Cargo.toml \
                --output "$root/tests/omicron/Cargo.nix" --formatter "alejandra --quiet" "$@"
            '';
          })
        ];
      };
    });
  };
}
