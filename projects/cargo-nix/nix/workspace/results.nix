# What a command returns: one derivation over the units it selected.
{lib}: let
  inherit (import ./units.nix {inherit lib;}) derivationsOf;
in rec {
  # What to call the result of a call, from the packages it selected.
  nameOf = crates: args: let
    names = map (crate: crate.package.name) crates;
    only = lib.head crates;
  in
    if lib.length crates == 1
    then "${only.package.name}-${only.package.version}"
    else if args.workspace or false
    then "workspace"
    else if lib.length names <= 3
    then lib.concatStringsSep "+" names
    else "${lib.head names}+${toString (lib.length names - 1)}-more";

  # One derivation that depends on every unit. A call for one package
  # also offers that package's units directly on the result.
  join = {
    toolchain,
    crates,
    args,
    suffix ? "",
    units,
    script,
  }: let
    only = lib.head crates;
  in
    toolchain.host.pkgs.runCommand "${nameOf crates args}${suffix}" {
      passthru =
        lib.optionalAttrs (lib.length crates == 1) units.${only.package.name}
        // {
          packages = units;
        };
      units = lib.concatMap derivationsOf (lib.attrValues units);
    }
    script;
}
