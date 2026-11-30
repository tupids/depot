# `cargo bench`: compiles the selected benchmarks and gives a program that
# runs them, for `nix run`. Benchmarks measure the machine they run on, so
# they are not run in a build.
{
  lib,
  resolved,
  unitsFor,
  nameOf,
  derivationArguments,
  ...
}: args: let
  # Cargo benches with the `bench` profile, which inherits `release`.
  arguments = {profile = "bench";} // args;
  inherit (resolved arguments "bench") crates toolchain;
  explicit = lib.any (flag: args ? ${flag}) [
    "lib"
    "bins"
    "tests"
    "benches"
    "examples"
    "allTargets"
  ];

  # Without a target flag cargo benches every target marked `bench`, which
  # is what `--benches` selects in a test build.
  units = unitsFor {
    inherit crates;
    args =
      if explicit
      then arguments
      else arguments // {benches = true;};
    verb = "test";
  };
  # Each package's units are single derivations or attribute sets of them.
  executables = lib.concatMap (
    package:
      lib.concatMap (unit:
        if lib.isDerivation unit
        then [unit]
        else lib.attrValues unit) (
        lib.filter (unit: unit != null) (lib.attrValues package)
      )
  ) (lib.attrValues units);
  runner = lib.optionalString (!toolchain.canRun) (toString toolchain.runner);
  name = "${nameOf crates args}-bench";
in
  assert lib.assertMsg (toolchain.canRun || toolchain.runner != null)
  "cargo-nix: this machine cannot run `${toolchain.triple}` executables. Give the toolchain a `runner`.";
    derivationArguments "bench" args (
      toolchain.host.pkgs.writeShellApplication {
        inherit name;
        # Arguments after `--` go to every benchmark, as with `cargo bench -- …`.
        text = ''
          for unit in ${lib.escapeShellArgs (map toString executables)}; do
            for executable in "$unit"/tests/* "$unit"/benches/*; do
              if [[ -x $executable ]]; then
                ${runner} "$executable" --bench "$@"
              fi
            done
          done
        '';
        derivationArgs.passthru = {
          packages = units;
        };
      }
    )
