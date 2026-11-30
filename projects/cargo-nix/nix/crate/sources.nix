# Turns the sources a crate or workspace can be given into what `lib.fileset`
# reads. A source only a build can produce, such as a derivation's output, is
# never read while evaluating, so it gives null.
{lib}: let
  # True when a string names a store path that already exists, such as a
  # fetched one, and no derivation has to be built to read it.
  fetched = value: let
    text = toString value;
  in
    lib.hasPrefix "${builtins.storeDir}/" text
    && !lib.any (context: context ? outputs) (lib.attrValues (builtins.getContext text));
in {
  # A source as a path, for a root to copy from.
  pathOf = value:
    if lib.isPath value
    then value
    else if value ? _isLibCleanSourceWith && lib.isPath value.origSrc
    then value.origSrc
    else if (lib.isString value || value ? outPath) && fetched value
    then /. + builtins.unsafeDiscardStringContext (toString value)
    else null;

  # A source as a fileset. A string stays whole, so it gives null.
  filesOf = value:
    if lib.isAttrs value && value._type or null == "fileset"
    then value
    else if lib.isPath value || (value ? _isLibCleanSourceWith && lib.isPath value.origSrc)
    then lib.fileset.fromSource value
    else null;
}
