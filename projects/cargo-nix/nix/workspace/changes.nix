# Settings for one derivation as overrideAttrs functions: `env` merges,
# `nativeBuildInputs` and `buildInputs` append, then each `overrideAttrs`
# applies. The crates module and a test call's `run` both take them.
{lib}: rec {
  fields = [
    "env"
    "nativeBuildInputs"
    "buildInputs"
    "overrideAttrs"
  ];

  # Empty settings add no function, so a derivation stays the same unless
  # something changes.
  of = settings: let
    empty = settings.env == {} && settings.nativeBuildInputs == [] && settings.buildInputs == [];
    declared = previous:
      lib.optionalAttrs (settings.env != {}) {env = (previous.env or {}) // settings.env;}
      // lib.optionalAttrs (settings.nativeBuildInputs != []) {
        nativeBuildInputs = (previous.nativeBuildInputs or []) ++ settings.nativeBuildInputs;
      }
      // lib.optionalAttrs (settings.buildInputs != []) {
        buildInputs = (previous.buildInputs or []) ++ settings.buildInputs;
      };
  in
    lib.optional (!empty) declared ++ settings.overrideAttrs;

  # A command's `run` argument, checked, as the same functions.
  ofArgument = command: given: let
    unknown = lib.subtractLists fields (lib.attrNames given);
  in
    assert lib.assertMsg (lib.isAttrs given)
    "cargo-nix: `${command}`'s `run` is a set of ${lib.concatStringsSep ", " fields}.";
    assert lib.assertMsg (unknown == [])
    "cargo-nix: `${command}`'s `run` takes no `${lib.head unknown}`. It takes ${lib.concatStringsSep ", " fields}, as a crate's `buildScript.run` does.";
      of {
        env = given.env or {};
        nativeBuildInputs = given.nativeBuildInputs or [];
        buildInputs = given.buildInputs or [];
        overrideAttrs = lib.toList (given.overrideAttrs or []);
      };

  apply = drv: changes: lib.foldl' (changed: change: changed.overrideAttrs change) drv changes;
}
