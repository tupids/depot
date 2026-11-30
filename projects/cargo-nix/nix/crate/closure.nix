# Every crate rustc has to locate to use `externs`, keyed by package.
# rustc looks up a proc-macro that a dependency used, but nothing that the
# proc-macro itself links.
{lib}:
lib.foldl' (
  found: extern:
    found
    // lib.optionalAttrs (!extern.crate.isProcMacro) extern.crate.transitive
    // {
      ${extern.crate.key} = extern.crate;
    }
) {}
