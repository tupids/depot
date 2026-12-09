# Finds the modules of a checkout: the top mod.nix, the folders its `members` name at every level,
# and in a workspace the modules it depends on, which its .workspace.toml maps into `.modules/`.
{lib}: let
  fields = ["workspace" "direnv" "members" "inputs" "module" "brawl"];

  nameOf = location: lib.removePrefix "users/" (lib.removePrefix "projects/" location);

  load = top: folder: location: let
    file = folder + "/mod.nix";
    value = import file;
    relative = lib.removePrefix "/" (lib.removePrefix (toString top) (toString folder));
    below = child: lib.removePrefix "${toString folder}/" (toString child);
    valid = child:
      builtins.isPath child
      && lib.hasPrefix "${toString folder}/" (toString child)
      && builtins.pathExists (child + "/mod.nix");
    unknown = builtins.attrNames (removeAttrs value fields);
    invalid = lib.filter (child: !valid child) (value.members or []);
    hasWorkspace = value ? workspace;
    settings = value.workspace or {};
    dependencies = settings.depends or [];
    direnv = value.direnv or false;

    children = map (child: let
      path = below child;
    in {
      inherit path;
      folder = child;
      # The monorepo's root names its members as the flake does, without `projects/` or `users/`.
      name =
        if location == ""
        then nameOf path
        else path;
      location =
        if location == ""
        then path
        else "${location}/${path}";
    }) (value.members or []);

    clashes = lib.intersectLists (map nameOf dependencies) (map (child: child.name) children);
  in
    assert lib.assertMsg (builtins.isAttrs value) "${toString file} has to be an attribute set";
    assert lib.assertMsg (unknown == []) "${toString file} has ${toString (map (name: "`${name}`") unknown)}, and a mod.nix may only have ${toString (map (name: "`${name}`") fields)}";
    assert lib.assertMsg (builtins.isAttrs settings && removeAttrs settings ["depends"] == {}) "${toString file} may only have `depends` in `workspace`";
    assert lib.assertMsg (builtins.isBool direnv) "${toString file} has to set `direnv` to true or false";
    assert lib.assertMsg (lib.all builtins.isString dependencies) "${toString file} has to list locations in `workspace.depends`, such as \"projects/cargo-nix\"";
    assert lib.assertMsg (invalid == []) "${toString file} lists ${toString invalid} in `members`, which is not a folder below it with a mod.nix";
    assert lib.assertMsg (clashes == []) "${toString file} has both a dependency and a member named ${toString clashes}";
      [
        {
          inherit location folder value dependencies children hasWorkspace direnv;
          name = nameOf location;
          dir =
            if relative == ""
            then "."
            else relative;
        }
      ]
      ++ lib.concatMap (child: load top child.folder child.location) children;
in {
  modules = top: let
    workspaceFile = top + "/.workspace.toml";
    # The top of a workspace has the .workspace.toml that `tupids repair` wrote in the monorepo. Its
    # `location` is the project's folder there, which a workspace cannot work out from its own
    # folders. The monorepo's root has the empty location, with or without the file.
    topLocation =
      if !builtins.pathExists workspaceFile
      then ""
      else lib.removePrefix "/" ((builtins.fromTOML (builtins.readFile workspaceFile)).metadata.location or (throw "${toString workspaceFile} has no `metadata.location`. Run `tupids repair` in the monorepo."));

    tree = load top top topLocation;

    # Only the modules that `workspace.depends` names are read from `.modules/`, each at its name, so a
    # name with a `/` in it works and any other folder there is ignored. A dependency that is in
    # neither place is left out here and reported as `missing` below.
    link = known: pending: let
      location = builtins.head pending;
      rest = builtins.tail pending;
      folder = top + "/.modules/${nameOf location}";
      has = modules: location: lib.any (m: m.location == location) modules;
      # A linked module brings its members, which another dependency may have linked already.
      found = lib.filter (m: !(has known m.location)) (load top folder location);
    in
      if pending == []
      then known
      else if has known location || !builtins.pathExists (folder + "/mod.nix")
      then link known rest
      else link (known ++ found) (rest ++ lib.concatMap (m: m.dependencies) found);

    all = link tree (lib.concatMap (m: m.dependencies) tree);
    byLocation = lib.listToAttrs (map (m: lib.nameValuePair m.location m) all);

    # The locations of the modules at or below each module.
    within = lib.mapAttrs (_: m: map (q: q.location) (lib.filter (q: q.location == m.location || m.location == "" || lib.hasPrefix "${m.location}/" q.location) all)) byLocation;

    # The same without the workspaces inside each module and what is below those, which a workspace
    # of the module leaves out.
    shownIn = lib.mapAttrs (location: lib.filter (q: !(lib.any (inner: inner != location && byLocation.${inner}.hasWorkspace && (q == inner || lib.hasPrefix "${inner}/" q)) within.${location}))) within;

    dependenciesOf = lib.mapAttrs (location: _: lib.concatMap (q: byLocation.${q}.dependencies) within.${location}) byLocation;

    missing = lib.concatMap (m: map (d: "${m.dir}/mod.nix has \"${d}\" in `workspace.depends`, which is not in this checkout") (lib.filter (d: !(byLocation ? ${d})) m.dependencies)) all;

    top' = builtins.head tree;
  in
    assert lib.assertMsg (missing == []) (lib.concatStringsSep "\n" missing);
    # Two modules with one name would give the same flake outputs.
    assert lib.assertMsg (lib.allUnique (map (m: m.name) all)) "two modules have the same name: ${toString (map (m: m.name) all)}"; {
      inherit tree byLocation nameOf;
      top = top';

      # The modules with `workspace` in their mod.nix, each of which has a workspace. The modules in
      # `.modules/` are left out, because their .workspace.toml files belong to other workspaces.
      workspaces = lib.filter (m: m.hasWorkspace) tree;

      # The modules a workspace of `m` has to map into `.modules/`: what `m` and the modules it
      # shows below it depend on, and what those depend on. The modules it shows are left out
      # because the workspace already has their files.
      needs = m: let
        reached = builtins.genericClosure {
          startSet = map (key: {inherit key;}) (lib.concatMap (q: byLocation.${q}.dependencies) shownIn.${m.location});
          operator = item: map (key: {inherit key;}) dependenciesOf.${item.key};
        };
      in
        map (item: byLocation.${item.key}) (lib.filter (item: !(lib.elem item.key shownIn.${m.location})) reached);
    };
}
