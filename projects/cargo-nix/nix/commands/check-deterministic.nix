# Compiles the metadata of each selected package's library a second time, and
# compares it with the build's own. Dependents are compiled against the
# metadata and linked with the code, so a library whose compile differs from
# run to run fails its dependents with E0463, far from the cause.
{
  lib,
  resolved,
  derivationArguments,
  ...
}: args: let
  inherit (resolved args "checkDeterministic") crates toolchain;
  inherit (toolchain.host) pkgs;

  # The same compile again, as a derivation of its own so Nix runs it.
  checkOf = crate: let
    name = "${crate.package.name}-${crate.package.version}";
    again = crate.metadataOnly.overrideAttrs (_: {compiledAgain = true;});
  in
    pkgs.runCommand "${name}-metadata-check" {} ''
      if ! cmp -s ${crate.metadataOnly}/lib/*.rmeta ${again}/lib/*.rmeta; then
        echo "cargo-nix: ${name} compiles to different metadata each time. The crates that use it then fail to link with E0463. A macro whose output changes between runs is the usual cause." >&2
        exit 1
      fi

      touch $out
    '';
  checks =
    lib.listToAttrs (map (crate: lib.nameValuePair crate.key (checkOf crate))
      (lib.filter (crate: crate.pipelinable or false) crates));
in
  derivationArguments "checkDeterministic" args (pkgs.runCommand "deterministic-checks" {
      checks = lib.attrValues checks;
      passthru = {inherit checks;};
    } ''
      touch $out
    '')
