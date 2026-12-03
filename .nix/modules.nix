{lib}: let
  perSystemOutputs = [
    "packages"
    "legacyPackages"
    "checks"
    "devShells"
    "apps"
    "buildJobs"
  ];

  collectionOutputs = [
    "nixosModules"
    "homeModules"
    "darwinModules"
    "flakeModules"
    "overlays"
    "templates"
    "nixosConfigurations"
    "homeConfigurations"
    "darwinConfigurations"
  ];

  # `load` skips an invalid include, and the `includes` check in the root mod.nix reports it.
  validInclude = folder: include:
    builtins.isPath include
    && lib.hasPrefix "${toString folder}/" (toString include)
    && builtins.pathExists (include + "/mod.nix");

  # `expected` is null for the checkout's top and for the modules in `.workspace/`, since a view
  # does not show where those are in the monorepo.
  load = top: folder: expected: let
    file = folder + "/mod.nix";
    value = import file;
    relative = lib.removePrefix "/" (lib.removePrefix (toString top) (toString folder));
    below = child: lib.removePrefix "${toString folder}/" (toString child);
    under = child:
      if value.location == ""
      then below child
      else "${value.location}/${below child}";
  in
    assert lib.assertMsg (builtins.isAttrs value && value ? location) "${toString file} has to be a module with a `location`";
    assert lib.assertMsg (lib.all builtins.isString (value.workspace.imports or [])) "${toString file} has to list locations in `workspace.imports`";
    assert lib.assertMsg (expected == null || value.location == expected) "${toString file} says its location is \"${value.location}\", but its parent puts it at \"${expected}\"";
      [
        (value
          // {
            name = lib.removePrefix "users/" (lib.removePrefix "projects/" value.location);
            dir =
              if relative == ""
              then "."
              else relative;
            # The module's folder, so that `import` on the module reads its default.nix.
            outPath = folder;
            requires = value.workspace.imports or [];
          })
      ]
      ++ lib.concatMap (child: load top child (under child)) (lib.filter (validInclude folder) (value.include or []));
in {
  # `top` has to be the monorepo, since a view has neither every module nor every source.
  invalidIncludes = top: modules:
    lib.concatMap (m:
      map (include: "${m.dir}/mod.nix includes ${toString include}, which is not a folder below it with a mod.nix")
      (lib.filter (include: !validInclude m.outPath include) (m.include or []))
      ++ lib.concatLists (lib.mapAttrsToList (path: source:
        if !builtins.pathExists (top + "/${source}")
        then ["${m.dir}/mod.nix mounts ${source}, which does not exist"]
        else if path != source && builtins.readFileType (top + "/${source}") != "directory"
        then ["${m.dir}/mod.nix mounts the file ${source} at ${path}, but josh mounts a file only at its own path"]
        else []) (m.workspace.includes or {})))
    modules;

  # The `exposed` modules give flake outputs. In a view, `all` adds the modules josh links into
  # `.workspace/`, which are only dependencies.
  modules = top: let
    workspace = top + "/.workspace";
    loaded = load top top null;
    linked = lib.optionals (builtins.pathExists workspace) (
      lib.concatMap (folder: load top (workspace + "/${folder}") null) (builtins.attrNames (builtins.readDir workspace))
    );
    everything = loaded ++ linked;
    byLocation = lib.listToAttrs (map (p: lib.nameValuePair p.location p) everything);

    # The locations of the modules at or below each module.
    within = lib.mapAttrs (_: p: map (q: q.location) (lib.filter (q: q.location == p.location || p.location == "" || lib.hasPrefix "${p.location}/" q.location) everything)) byLocation;

    requiresOf = lib.mapAttrs (location: _: lib.concatMap (q: byLocation.${q}.requires) within.${location}) byLocation;

    # The modules a josh view of `p` has to link into `.workspace/`. Modules below `p` are left out
    # because the view already has their files.
    needs = p: let
      reached = builtins.genericClosure {
        startSet = map (key: {inherit key;}) requiresOf.${p.location};
        operator = item: map (key: {inherit key;}) requiresOf.${item.key};
      };
    in
      map (item: byLocation.${item.key}) (lib.filter (item: !(lib.elem item.key within.${p.location})) reached);

    withNeeds = p: p // {needs = needs p;};
    exposed = map withNeeds loaded;
    all = exposed ++ map withNeeds linked;
    missing = lib.concatMap (p: map (r: "${p.dir}/mod.nix imports \"${r}\" in `workspace.imports`, which is not in this checkout") (lib.filter (r: !(byLocation ? ${r})) p.requires)) all;
  in
    assert lib.assertMsg (missing == []) (lib.concatStringsSep "\n" missing);
    # Two modules with one name would silently merge their outputs.
    assert lib.assertMsg (lib.allUnique (map (p: p.name) all)) "two modules have the same name: ${toString (map (p: p.name) all)}"; {
      inherit exposed all;
      root = builtins.head exposed;
      byName = lib.listToAttrs (map (p: lib.nameValuePair p.name p) all);
    };

  # A flake has one formatter per system, so a module's formatter becomes its `<name>/fmt` package.
  rename = name: outputs: let
    prefix = lib.mapAttrs' (n:
      lib.nameValuePair (
        if name == ""
        then n
        else if n == "default"
        then name
        else "${name}/${n}"
      ));
    formatters = lib.filterAttrs (_: fmt: fmt != null) (outputs.formatter or {});
    withFormatter =
      removeAttrs outputs ["formatter"]
      // {
        packages = lib.recursiveUpdate (outputs.packages or {}) (
          lib.mapAttrs (_: fmt: {inherit fmt;}) formatters
        );
      };
  in
    lib.mapAttrs (
      output: value:
        if lib.elem output perSystemOutputs
        then lib.mapAttrs (_: prefix) value
        else if lib.elem output collectionOutputs
        then prefix value
        # deploy-rs keeps its machines in `deploy.nodes`.
        else if output == "deploy"
        then value // {nodes = prefix (value.nodes or {});}
        # A module's `lib` is one value, so it goes under its name whole.
        else if output == "lib" && name != ""
        then {${name} = value;}
        else value
    )
    withFormatter;
}
