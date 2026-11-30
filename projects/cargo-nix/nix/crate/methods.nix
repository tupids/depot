# A crate is a derivation with extra attributes, which the derivation's own
# overrideAttrs would drop. Its `override` keeps them. The crates module is
# how users change a crate, so these are internal.
{lib}: wrap: crate:
crate
// {
  override = change: wrap (crate.override change);
}
