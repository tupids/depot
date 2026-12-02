# Cargo's feature resolver, run for the packages a call selects, as
# `resolver = "2"` and `"3"` do, or as `"1"` does for a workspace that asks
# for it.
#
# It follows `cargo/core/resolver/features.rs`. Facts are closed over with
# `builtins.genericClosure`:
#   P  a package is part of the build
#   F  a feature of a package is enabled
#   D  an optional dependency of a package is enabled
#   W  a weak `dep?/feature` waits for its dependency to be enabled
# Every fact is scoped to a category. `target` is code for the platform being
# built for. `host` is build scripts, proc-macros and everything below them.
{lib}: let
  inherit
    (lib)
    concatMap
    elem
    filter
    hasPrefix
    hasSuffix
    removePrefix
    removeSuffix
    ;

  parseFeatureValue = value:
    if hasPrefix "dep:" value
    then {
      type = "dep";
      dep = removePrefix "dep:" value;
    }
    else let
      parts = lib.splitString "/" value;
      dep = lib.head parts;
    in
      if lib.length parts == 2
      then {
        type = "depFeature";
        dep = removeSuffix "?" dep;
        feature = lib.elemAt parts 1;
        weak = hasSuffix "?" dep;
      }
      else {
        type = "feature";
        feature = value;
      };

  tomlName = dependency: dependency.rename or dependency.name;
  kindOf = dependency: dependency.kind or "normal";
  isOptional = dependency: dependency.optional or false;

  isProcMacro = package: lib.any (target: target.kind == "lib" && elem "proc-macro" target.crate_types) package.targets;
in {
  inherit isProcMacro tomlName kindOf;

  resolve = {
    packages,
    # The keys of the packages asked for. Cargo resolves them together, so
    # a dependency they share gets the features all of them need.
    roots,
    # Features as on cargo's command line: a name, `dependency/feature`,
    # or `package/feature` for one of the roots.
    features ? [],
    noDefaultFeatures ? false,
    # Dev-dependencies take part only when a test, bench or example is built.
    dev ? false,
    cfg,
    hostCfg,
    # The workspace's `resolver`. Version 1 gives a package the same features
    # wherever it is built, and lets dev-dependencies and dependencies for
    # other platforms add to them.
    version,
  }: let
    fact = type: pkg: cat: a: b: {
      key = "${type}|${pkg}|${cat}|${a}|${b}";
      inherit
        type
        pkg
        cat
        a
        b
        ;
    };
    packageFact = pkg: cat: fact "P" pkg cat "" "";
    featureFact = pkg: cat: feature: fact "F" pkg cat feature "";
    optionalFact = pkg: cat: dep: fact "D" pkg cat dep "";
    weakFact = pkg: cat: dep: feature: fact "W" pkg cat dep feature;

    procMacros = lib.mapAttrs (_: isProcMacro) packages;

    lockedPackage = pkg: dependency:
      dependency.package
          or (throw "cargo-nix: `${pkg}` needs `${dependency.name}`, which is not in Cargo.nix. Regenerate it.");

    # Cargo builds a proc-macro for the host even when it is what was asked for.
    rootCategory = root:
      if isProcMacro (packages.${root} or (throw "cargo-nix: no package `${root}` in Cargo.nix"))
      then "host"
      else "target";

    # A selected proc-macro is also resolved for the target, so its
    # dependencies' features join the target side there. Cargo does this in
    # case the package has other targets, and says so in its source.
    resolvedIn = root:
      if rootCategory root == "host"
      then ["host" "target"]
      else ["target"];

    # Build-dependencies and proc-macros move to the host category, and
    # nothing below them comes back.
    buildCategoryOf = pkg: cat: dependency:
      if cat == "host"
      then "host"
      else if kindOf dependency == "build" || procMacros.${lockedPackage pkg dependency}
      then "host"
      else "target";

    # The dependency declarations of a package that apply in a category.
    # A build-dependency's platform is matched against the build machine.
    # Dev-dependencies count only for the selected packages, not for the
    # members those reach. They count on every side a selected package is
    # resolved on, so in a dev-dependency cycle a feature can come back to
    # the host side of the package.
    buildUsable =
      lib.mapAttrs (
        key: package:
          lib.genAttrs ["target" "host"] (
            cat:
              filter (
                dependency: let
                  kind = kindOf dependency;
                  platform =
                    if kind == "build" || cat == "host"
                    then hostCfg
                    else cfg;
                in
                  (kind != "dev" || (dev && elem key roots)) && (!(dependency ? target) || dependency.target platform)
              )
              package.dependencies
          )
      )
      packages;

    # The facts of one resolution, following the given rules: which category
    # a dependency is resolved in, which declarations apply, and which
    # categories a root is resolved in.
    closeWith = {
      categoryOf,
      usable,
      resolvedIn,
    }: let
      named = pkg: cat: name:
        filter (dependency: tomlName dependency == name) usable.${pkg}.${cat};

      # Facts that follow from a dependency edge being part of the build.
      edgeFacts = pkg: cat: dependency: let
        dep = lockedPackage pkg dependency;
        depCat = categoryOf pkg cat dependency;
        wantsDefault = (dependency.uses_default_features or true) && packages.${dep}.features ? default;
      in
        [(packageFact dep depCat)]
        ++ map (featureFact dep depCat) (dependency.features or [])
        ++ lib.optional wantsDefault (featureFact dep depCat "default");

      valueFacts = pkg: cat: value:
        if value.type == "feature"
        then [(featureFact pkg cat value.feature)]
        else if value.type == "dep"
        then [(optionalFact pkg cat value.dep)]
        else
          concatMap (
            dependency: let
              onDependency = featureFact (lockedPackage pkg dependency) (categoryOf pkg cat dependency) value.feature;
            in
              if !isOptional dependency
              then [onDependency]
              else if value.weak
              then [(weakFact pkg cat value.dep value.feature)]
              else
                [
                  (optionalFact pkg cat value.dep)
                  onDependency
                ]
                # `dep/feature` also turns on the implicit feature named after
                # the dependency. It does not exist when `dep:` syntax hides it.
                ++ lib.optional (packages.${pkg}.features ? ${value.dep}) (featureFact pkg cat value.dep)
          ) (named pkg cat value.dep);

      operator = current:
        if current.type == "P"
        then
          concatMap (edgeFacts current.pkg current.cat) (
            filter (dependency: !isOptional dependency) usable.${current.pkg}.${current.cat}
          )
        else if current.type == "D"
        then concatMap (edgeFacts current.pkg current.cat) (named current.pkg current.cat current.a)
        else if current.type == "F"
        then
          concatMap (valueFacts current.pkg current.cat) (
            map parseFeatureValue (packages.${current.pkg}.features.${current.a} or [])
          )
        else [];

      close = startSet:
        builtins.genericClosure {
          inherit startSet operator;
        };

      # A weak feature needs two facts at once, which a closure step cannot see. They are applied
      # between closures until nothing new appears, and each round closes over the new facts alone.
      settle = facts: let
        known = lib.genAttrs (map (current: current.key) facts) (_: true);
        has = candidate: known ? ${candidate.key};
        weak = concatMap (
          current:
            map (
              dependency:
                featureFact (lockedPackage current.pkg dependency) (categoryOf current.pkg current.cat dependency) current.b
            ) (named current.pkg current.cat current.a)
        ) (filter (current: current.type == "W" && has (optionalFact current.pkg current.cat current.a)) facts);

        new = filter (candidate: !has candidate) weak;
      in
        if new == []
        then facts
        else
          settle (facts
            ++ builtins.genericClosure {
              startSet = new;
              operator = current: filter (candidate: !has candidate) (operator current);
            });

      rootByName = lib.listToAttrs (map (root: lib.nameValuePair packages.${root}.name root) roots);

      # What one command-line feature turns on, following cargo: a plain name
      # goes to every root that has it, and `name/feature` means that
      # feature of the root called `name` when there is one, and otherwise of
      # the dependency called `name`.
      requested = feature: let
        value = parseFeatureValue feature;
        named = rootByName.${value.dep} or null;
        found =
          if value.type == "feature"
          then
            concatMap (
              root:
                lib.optionals (packages.${root}.features ? ${feature}) (
                  map (cat: featureFact root cat feature) (resolvedIn root)
                )
            )
            roots
          else if value.type == "depFeature" && named != null
          then
            lib.optionals (packages.${named}.features ? ${value.feature}) (
              map (cat: featureFact named cat value.feature) (resolvedIn named)
            )
          else concatMap (root: concatMap (cat: valueFacts root cat value) (resolvedIn root)) roots;
      in
        assert lib.assertMsg (found != [])
        "cargo-nix: none of ${
          lib.concatStringsSep ", " (map (root: packages.${root}.name) roots)
        } has the feature `${feature}`"; found;

      start =
        concatMap (
          root:
            concatMap (
              cat:
                [(packageFact root cat)]
                ++ lib.optional (!noDefaultFeatures && packages.${root}.features ? default) (featureFact root cat "default")
            ) (resolvedIn root)
        )
        roots
        ++ concatMap requested features;
    in
      settle (close start);

    # Version 1 resolves features in one category, with every platform's
    # dependencies and the roots' dev-dependencies, as cargo's v1 resolver
    # does. What is built still follows the build rules below.
    featureFacts =
      if version == "1"
      then
        closeWith {
          categoryOf = _: _: _: "target";
          usable =
            lib.mapAttrs (
              key: package:
                lib.genAttrs ["target" "host"] (
                  _: filter (dependency: kindOf dependency != "dev" || elem key roots) package.dependencies
                )
            )
            packages;
          resolvedIn = _: ["target"];
        }
      else
        closeWith {
          categoryOf = buildCategoryOf;
          usable = buildUsable;
          inherit resolvedIn;
        };

    byNode = lib.groupBy (current: "${current.cat}|${current.pkg}") featureFacts;
    ofType = type: node: map (current: current.a) (filter (current: current.type == type) node);

    # Under version 1 a package has one set of features and optional
    # dependencies, kept in the target category.
    featuresOf = pkg: cat: ofType "F" (byNode."${featureCategory cat}|${pkg}" or []);
    enabledOf = pkg: cat: ofType "D" (byNode."${featureCategory cat}|${pkg}" or []);
    featureCategory = cat:
      if version == "1"
      then "target"
      else cat;

    # The packages built, in the category each is built in. Version 2 has
    # them as facts already. Version 1 walks the build rules, through the
    # optional dependencies its features enabled.
    built =
      if version == "1"
      then
        builtins.genericClosure {
          startSet = concatMap (root:
            map (cat: {
              key = "${cat}|${root}";
              pkg = root;
              inherit cat;
            }) (resolvedIn root))
          roots;
          operator = node:
            map (dependency: let
              pkg = lockedPackage node.pkg dependency;
              cat = buildCategoryOf node.pkg node.cat dependency;
            in {
              key = "${cat}|${pkg}";
              inherit pkg cat;
            }) (filter (dependency: !isOptional dependency || elem (tomlName dependency) (enabledOf node.pkg node.cat)) buildUsable.${node.pkg}.${node.cat});
        }
      else filter (current: current.type == "P") featureFacts;

    category = cat:
      lib.listToAttrs (
        map (
          current: let
            enabled = enabledOf current.pkg cat;
          in
            lib.nameValuePair current.pkg {
              features = lib.sort lib.lessThan (featuresOf current.pkg cat);
              dependencies = map (
                dependency:
                  dependency
                  // {
                    package = lockedPackage current.pkg dependency;
                    category = buildCategoryOf current.pkg cat dependency;
                  }
              ) (filter (dependency: !isOptional dependency || elem (tomlName dependency) enabled) buildUsable.${current.pkg}.${cat});
            }
        ) (filter (current: current.cat == cat) built)
      );
  in {
    rootCategories = lib.genAttrs roots rootCategory;
    target = category "target";
    host = category "host";
  };
}
