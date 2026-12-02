{lib}: let
  mkCrate = import ./default.nix {inherit lib;};
  sourceOf = import ./source.nix {inherit lib;};
  sources = import ./sources.nix {inherit lib;};
  profiles = import ./profile.nix {inherit lib;};
  methods = import ./methods.nix {inherit lib;};
  inherit (import ./names.nix {inherit lib;}) crateName libTarget;
  inherit (import ../workspace/features.nix {inherit lib;}) kindOf;
in
  # Turns a resolution into derivations. `target` and `host` are fixpoints keyed
  # by package, so an overridden crate reaches everything that depends on it.
  {
    data,
    toolchain,
    resolution,
    dev,
    overlays,
    # The name of the cargo profile to build with.
    profile,
    remapMemberPaths,
    pipelining,
  }: let
    externName = dependency:
      crateName (dependency.rename or (libTarget data.packages.${dependency.package}).name);

    # A package can be declared twice, as a normal and as a dev dependency.
    uniqueByName = externs: lib.attrValues (lib.listToAttrs (map (extern: lib.nameValuePair extern.name extern) externs));

    # A crate is a derivation with extra attributes, which the derivation's own
    # `overrideAttrs` would drop. The methods go through `override` to keep them.
    wrap = crate: methods wrap crate;
    overridable = function: args: wrap (lib.makeOverridable function args);

    members = lib.genAttrs (lib.attrValues data.members) (_: null);
    root = sources.pathOf data.root;
    srcs = lib.mapAttrs (_: package:
      sourceOf {
        inherit package;
        inherit (data) root;
        inherit (toolchain.host) pkgs;
      })
    data.packages;

    scope = cat: scopeToolchain: let
      base = final:
        lib.mapAttrs (
          key: node: let
            ofKind = kind:
              uniqueByName (
                map
                (dependency: {
                  name = externName dependency;
                  crate =
                    (
                      if dependency.category == cat
                      then final
                      else sets.${dependency.category}
                    )
                    .${
                      dependency.package
                    };
                })
                (lib.filter (dependency: kindOf dependency == kind) node.dependencies)
              );
            package = data.packages.${key};
            isMember = members ? ${key};
            settings = isHost:
              profiles.settingsFor {
                profiles = data.profiles or {};
                name = profile;
                inherit package isMember isHost;
              };
          in
            overridable mkCrate {
              inherit key package;
              inherit (node) features;
              toolchain = scopeToolchain;
              inherit root;
              src = srcs.${key};
              deps = ofKind "normal";
              buildDeps = ofKind "build";
              devDeps = ofKind "dev";
              inherit isMember;
              profile = settings (cat == "host");
              buildScriptProfile = settings true;
              # A test links its dependencies, and cargo ignores `panic` for
              # tests. The whole test build keeps unwinding.
              canAbort = cat == "target" && !dev;
              remapPath = !isMember || remapMemberPaths;
              inherit pipelining;
            }
        )
        resolution.${cat}
        // {
          toolchain = scopeToolchain;
          # The platform's own package set, null for a target without one.
          pkgs = scopeToolchain.targetPkgs;
          inherit (scopeToolchain) triple;
          target = scopeToolchain.name;
          category =
            if cat == "host"
            then "host"
            else if dev
            then "dev"
            else "regular";
        };
    in
      lib.fix (lib.extends (lib.composeManyExtensions overlays) base);

    sets = {
      target = scope "target" toolchain;
      host = scope "host" toolchain.host;
    };
  in
    sets
