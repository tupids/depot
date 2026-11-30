# The packages a call selects, as cargo's `-p`, `--workspace` and
# `--exclude` would, by their keys in Cargo.nix.
{
  lib,
  data,
}: let
  memberNames = lib.attrNames data.members;
  memberKey = name:
    data.members.${name}
      or (throw "cargo-nix: `${name}` is not a workspace member. Members: ${lib.concatStringsSep ", " memberNames}");
in
  {
    package ? null,
    packages ? null,
    workspace ? false,
    exclude ? [],
    src ? null,
    ...
  }: let
    ways = lib.count (given: given) [
      (package != null)
      (packages != null)
      workspace
      (src != null)
    ];
    names =
      if ways == 0
      then
        # A plain `cargo build` at the workspace root.
        data.defaultMembers or memberNames
      else if workspace
      then lib.subtractLists exclude memberNames
      else if packages != null
      then lib.unique packages
      else if package != null
      then [package]
      else [(lib.importTOML (src + "/Cargo.toml")).package.name];
  in
    assert lib.assertMsg (
      ways <= 1
    ) "cargo-nix: pass at most one of `package`, `packages`, `workspace` and `src`";
    # A source given to one call would not reach the crate when another call
    # builds it as a dependency, so a crate's source is changed once, for
    # every call.
    assert lib.assertMsg (src == null || builtins.isPath src)
    "cargo-nix: a command's `src` only names a member, as a plain path. To change what a crate is built from, for every call, set it in the crates module: cargo.extend { crates.<name>.src = …; }";
    assert lib.assertMsg (
      exclude == [] || workspace
    ) "cargo-nix: `exclude` only applies with `workspace = true`";
    assert lib.assertMsg (names != []) "cargo-nix: no package is selected";
    # Naming a package that does not exist is an error for `exclude` too.
    assert lib.all (name: memberKey name != null) exclude;
      map memberKey names
