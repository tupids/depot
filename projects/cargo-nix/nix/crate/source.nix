# Fetching uses the build machine's packages, so a crate's source is the
# same store path whichever platform it is compiled for.
{lib}: {
  package,
  root,
  pkgs,
}: let
  inherit (package) source;

  sources = import ./sources.nix {inherit lib;};
  rootPath = sources.pathOf root;
  directory =
    if source.path == "."
    then rootPath
    else rootPath + "/${source.path}";

  # A local package is built from its Rust files alone, and from what the
  # workspace's own source keeps of them. Fetched packages are kept whole, as
  # published.
  rustFiles = lib.cleanSourceWith {
    src = directory;
    name = "source";
    filter = import ./rust-files.nix {inherit lib;};
  };
in
  if source.type == "crates-io"
  then
    import ../vendor/crates-io.nix {
      inherit pkgs;
      inherit (package) name version;
      inherit (source) sha256;
    }
  else if source.type == "git"
  then let
    checkout = (import ../vendor/git.nix {inherit lib;}).fetch pkgs {inherit (source) url rev narHash;};
  in
    if source.subdir == "."
    then "${checkout}"
    else "${checkout}/${source.subdir}"
  else if rootPath == null
  then "${root}/${source.path}"
  else if lib.isPath root || sources.filesOf root == null
  then rustFiles
  # A filtered workspace source. The package's directory stays the root of what is kept, so the
  # package is built from the same source as with the plain path when the filter keeps its files.
  else
    lib.cleanSourceWith {
      src = rustFiles;
      inherit (root) filter;
    }
