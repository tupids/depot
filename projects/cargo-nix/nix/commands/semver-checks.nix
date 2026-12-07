# `cargo semver-checks`: each selected library's rustdoc JSON, from `doc`,
# compared with the same library's in the baseline workspace.
{
  lib,
  resolved,
  nameOf,
  derivationArguments,
  libTarget,
  crateName,
  ...
} @ shared: args: let
  inherit (resolved args "semverChecks") crates toolchain;
  inherit (toolchain.host) pkgs;
  libraries = lib.filter (crate: libTarget crate.package != null) crates;
  # The baseline is selected by package name, as a member's path there may
  # differ.
  selection =
    {
      packages = map (crate: crate.package.name) libraries;
      noDeps = true;
      json = true;
    }
    // lib.getAttrs (lib.filter (name: args ? ${name}) ["features" "noDefaultFeatures" "allFeatures"]) args;
  current = import ./doc.nix shared selection;
  baseline = args.baseline.doc selection;
in
  assert lib.assertMsg (args ? baseline) "cargo-nix: `semverChecks` needs `baseline`, the workspace to compare with.";
  assert lib.assertMsg (libraries != []) "cargo-nix: `semverChecks` compares libraries, and none of the selected packages has one.";
    derivationArguments "semverChecks" args (
      pkgs.runCommand "${nameOf crates args}-semver-checks" {
        nativeBuildInputs = [pkgs.cargo-semver-checks];
      } ''
        # cargo-semver-checks keeps a cache in the home directory.
        export HOME=$TMPDIR

        ${lib.concatMapStrings (crate: let
            file = "${crateName (libTarget crate.package).name}.json";
          in ''
            cargo-semver-checks semver-checks --color never \
              --baseline-rustdoc ${baseline}/${file} --current-rustdoc ${current}/${file}
          '')
          libraries}
        touch $out
      ''
    )
