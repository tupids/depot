# Finds the modules of a checkout: the top mod.nix, the folders its `members` name at every level,
# and in a view the dependencies josh links into `.modules/`.
{lib}: let
  fields = ["workspace" "dependencies" "members" "inputs" "module"];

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
    dependencies = value.dependencies or [];
    settings = value.workspace or {};
    josh = settings.josh or false;
    direnv = settings.direnv or false;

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
    assert lib.assertMsg (builtins.isAttrs settings && removeAttrs settings ["josh" "direnv"] == {} && builtins.isBool josh && builtins.isBool direnv) "${toString file} may only have `josh` and `direnv` in `workspace`, each true or false";
    # The monorepo's root is told apart from a view by having no workspace.josh.
    assert lib.assertMsg (!(josh && location == "")) "${toString file} is the monorepo's root, which cannot have a view";
    # Only a view links other modules into `.modules/`, so a module without one could not find them.
    assert lib.assertMsg (dependencies == [] || josh) "${toString file} has `dependencies`, which need a view. Add `workspace.josh = true;` to it";
    assert lib.assertMsg (lib.all builtins.isString dependencies) "${toString file} has to list locations in `dependencies`, such as \"projects/cargo-nix\"";
    assert lib.assertMsg (invalid == []) "${toString file} lists ${toString invalid} in `members`, which is not a folder below it with a mod.nix";
    assert lib.assertMsg (clashes == []) "${toString file} has both a dependency and a member named ${toString clashes}";
      [
        {
          inherit location folder value dependencies children josh direnv;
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
    joshFile = top + "/workspace.josh";
    # The monorepo's root has no workspace.josh, and the top of a view has the one `tupids repair`
    # wrote in the monorepo. Its first line is the project's location there, which a view cannot
    # work out from its own folders.
    isView = builtins.pathExists joshFile;
    firstLine = builtins.head (lib.splitString "\n" (builtins.readFile joshFile));
    topLocation =
      if !isView
      then ""
      else if lib.hasPrefix "# " firstLine
      then lib.removePrefix "# " firstLine
      else throw "${toString joshFile} has to start with a comment that holds the project's location. Run `tupids repair` in the monorepo.";

    tree = load top top topLocation;

    # Only the modules that `dependencies` name are read from `.modules/`, each at its name, so a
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

    dependenciesOf = lib.mapAttrs (location: _: lib.concatMap (q: byLocation.${q}.dependencies) within.${location}) byLocation;

    missing = lib.concatMap (m: map (d: "${m.dir}/mod.nix has \"${d}\" in `dependencies`, which is not in this checkout") (lib.filter (d: !(byLocation ? ${d})) m.dependencies)) all;

    top' = builtins.head tree;
  in
    assert lib.assertMsg (missing == []) (lib.concatStringsSep "\n" missing);
    # Two modules with one name would give the same flake outputs.
    assert lib.assertMsg (lib.allUnique (map (m: m.name) all)) "two modules have the same name: ${toString (map (m: m.name) all)}"; {
      inherit tree byLocation nameOf;
      top = top';

      # The modules with `workspace.josh = true`, each of which has a josh view. The modules in
      # `.modules/` are left out, because their workspace.josh files belong to other views.
      views = lib.filter (m: m.josh) tree;

      # The modules a josh view of `m` has to link into `.modules/`: what `m` and the modules below
      # it depend on, and what those depend on. Modules below `m` are left out because the view
      # already has their files.
      needs = m: let
        reached = builtins.genericClosure {
          startSet = map (key: {inherit key;}) dependenciesOf.${m.location};
          operator = item: map (key: {inherit key;}) dependenciesOf.${item.key};
        };
      in
        map (item: byLocation.${item.key}) (lib.filter (item: !(lib.elem item.key within.${m.location})) reached);
    };
}
