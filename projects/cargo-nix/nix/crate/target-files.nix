# Splits a member's files into one region per target, as filesets keyed by
# `kind/name`. The directory holding a target's entry point is that target's,
# and the lib's when several entry points share it. A file belongs to the
# deepest such directory holding it, and a target sees the files of its own
# directories, its own entry point, and files no target owns, such as
# Cargo.toml. It never sees another target's entry point or directory, so
# editing a binary does not rebuild the library. Files outside the crate's
# directory are seen by every target. The ownership is worked out once, and
# nothing is copied until a region is turned into a source.
{lib}: {
  # The crate's files, as a fileset.
  files,
  # The crate's directory, as a path.
  directory,
  package,
}: let
  id = target: "${target.kind}/${target.name}";
  entries = map (target: target.src_path) package.targets;

  # An entry point at the crate's root, such as build.rs, owns no directory.
  directoryOf = target: let
    parent = dirOf target.src_path;
  in
    if parent == "."
    then null
    else parent;
  directories = lib.unique (lib.filter (parent: parent != null) (map directoryOf package.targets));
  owners = lib.genAttrs directories (parent: let
    inside = lib.filter (target: directoryOf target == parent) package.targets;
    libraries = lib.filter (target: target.kind == "lib") inside;
  in
    map id (
      if libraries != []
      then libraries
      else inside
    ));

  # The deepest owned directory holding a path, itself included.
  ownerOf = relative: let
    parts = lib.splitString "/" relative;
    prefixes = lib.genList (count: lib.concatStringsSep "/" (lib.take (count + 1) parts)) (lib.length parts);
    owned = lib.filter (prefix: owners ? ${prefix}) prefixes;
  in
    if owned == []
    then null
    else lib.last owned;
  visibleTo = me: relative: let
    owner = ownerOf relative;
  in
    owner == null || lib.elem me owners.${owner};

  outside = lib.fileset.difference files directory;

  region = target: let
    mine = visibleTo (id target);
    filter = path: type: let
      relative = lib.removePrefix "${toString directory}/" (toString path);
    in
      if type == "directory"
      then lib.hasPrefix "${relative}/" target.src_path || mine relative
      else relative == target.src_path || (!(lib.elem relative entries) && mine relative);
    visible = lib.fileset.fromSource (lib.cleanSourceWith {
      src = directory;
      inherit filter;
    });
  in
    lib.fileset.union outside (lib.fileset.intersection files visible);
in
  lib.listToAttrs (map (target: lib.nameValuePair (id target) (region target)) package.targets)
