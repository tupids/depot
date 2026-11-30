{
  description = "Build-time benchmarks of cargo-nix against other Nix builders and plain cargo";

  # A flake of its own, so the builders compared here stay out of the main
  # flake's lock and nobody using the library fetches them. It is evaluated
  # from the repository's git tree, so the library and the generator come
  # from ../ in the same checkout. nixpkgs is locked to the main flake's
  # revision, so both build with the same rustc.
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    crane.url = "github:ipetkov/crane";
    naersk = {
      url = "github:nix-community/naersk";
      inputs.nixpkgs.follows = "nixpkgs";
      inputs.fenix.follows = "";
    };
  };

  outputs = {
    nixpkgs,
    crane,
    naersk,
    ...
  }: let
    inherit (nixpkgs) lib;
    cargo-nix = import ../nix/lib.nix {inherit lib;};
    forAllSystems = function:
      lib.genAttrs [
        "x86_64-linux"
        "aarch64-linux"
      ] (system: function nixpkgs.legacyPackages.${system});
    projects = builtins.attrNames (lib.filterAttrs (_: type: type == "directory") (builtins.readDir ./projects));
    # The compiler and cargo every project is generated, edited and built with.
    toolchain = pkgs: {inherit (pkgs) rustc cargo;};

    # A project's default.nix, with what it takes.
    spec = pkgs: project:
      import ./projects/${project} {
        inherit pkgs;
        toolchain = toolchain pkgs;
      };

    # A project's builder, called with what every builder takes. `bench` holds
    # the scripts its actions run, from helpers.nix.
    target = pkgs: project: builder:
      (spec pkgs project).builders.${builder} {
        inherit pkgs cargo-nix crane naersk;
        bench = import ./helpers.nix {inherit pkgs cargo-nix project builder;};
      };
  in {
    # The derivation a builder's Nix action builds, from a plan's copy of the
    # source. A new salt gives every Rust derivation a new hash: each builder
    # passes `rustc` in the way it takes a custom toolchain. Only rustc's
    # wrapper rebuilds for it, so the toolchain and fetched crates stay cached.
    lib = forAllSystems (pkgs: {
      build = {
        project,
        builder,
        action,
        src,
        salt,
      }: let
        rustc = pkgs.rustc.overrideAttrs {benchSalt = salt;};
      in {
        build = (target pkgs project builder).actions.${action}.derivation {inherit src rustc;};
        inherit rustc;
      };
    });

    # plans.<project>.<builder>: what bench.py runs and times, from plan.nix.
    legacyPackages = forAllSystems (pkgs: {
      plans = lib.genAttrs projects (project:
        lib.mapAttrs (name: _:
          import ./plan.nix {
            inherit pkgs name;
            spec = spec pkgs project;
            target = target pkgs project name;
          })
        (spec pkgs project).builders);
    });

    packages = forAllSystems (pkgs: {
      # The runner. It only builds a plan and runs its scripts with the
      # caller's nix, so evaluation is timed with the nix in use.
      default = pkgs.stdenvNoCC.mkDerivation {
        name = "cargo-nix-bench";
        src = ./bench.py;
        dontUnpack = true;
        nativeBuildInputs = [pkgs.mypy];
        buildPhase = ''
          mypy --strict --no-incremental $src
        '';
        installPhase = ''
          mkdir -p $out/bin
          { echo '#!${pkgs.python3.interpreter}'; cat $src; } > $out/bin/cargo-nix-bench
          chmod +x $out/bin/cargo-nix-bench
        '';
        meta.mainProgram = "cargo-nix-bench";
      };

      # Rewrites the generated files of the named projects, or of all of them,
      # with each builder's `generate`, after a pin changes.
      generate = pkgs.writeShellApplication {
        name = "cargo-nix-bench-generate";
        runtimeInputs = [pkgs.git];
        text =
          ''
            repo=$(git rev-parse --show-toplevel)
            work=$(mktemp -d)
            trap 'rm -rf "$work"' EXIT
            wanted=" $* "
          ''
          + lib.concatMapStrings (project:
            lib.concatStrings (lib.mapAttrsToList (builder: _: let
              called = target pkgs project builder;
            in
              lib.optionalString (called ? generate) ''
                if [[ $# -eq 0 || $wanted == *" ${project} "* ]]; then
                  echo "generating ${project}/${builder}" >&2
                  rm -rf "$work/src"
                  cp -r ${(spec pkgs project).source} "$work/src"
                  chmod -R u+w "$work/src"
                  ${called.generate} "$work"
                  ${lib.concatMapStrings (file: ''
                  cp "$work/src/${file}" "$repo/bench/projects/${project}/${builder}/${file}"
                '') (lib.attrNames (called.files or {}))}
                fi
              '')
            (spec pkgs project).builders))
          projects;
      };
    });
  };
}
