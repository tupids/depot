# A workspace managed by cargo-hakari. Its workspace-hack crate depends on
# every shared dependency with the features of all members, so each member
# builds the same copy.
{
  lib,
  workspace,
  prints,
  fails,
  ...
}: let
  memchrOf = workspace: package: (workspace.crates {inherit package;}).transitive."memchr-2.8.3";
  memchr = memchrOf workspace;

  withoutHack = workspace.extend {
    crates.alpha = {base, ...}: {
      default.deps = lib.mkForce (lib.filter (dep: dep.name != "workspace_hack") base.deps);
    };
  };

  # The hack without its dependencies, which then unifies nothing. The members
  # still depend on it.
  disabled = workspace.extend {
    crates.workspace-hack.manifest.dependencies = lib.mkForce [];
  };

  # Only alpha stops depending on the hack.
  alphaOnly = workspace.extend {
    crates.alpha = {package, ...}: {
      manifest.dependencies = lib.mkForce (lib.filter (dependency: dependency.name != "workspace-hack") package.dependencies);
    };
  };
  features = workspace: arguments: (workspace.resolve arguments).target."memchr-2.8.3";
  manifestOf = module: (workspace.extend {crates.alpha = module;}).resolve {package = "alpha";};
in {
  facts = {
    "a manifest cannot change what identifies a package" = fails (manifestOf {manifest.version = "9.9.9";});
    "a manifest change cannot use the crate set" = fails (manifestOf ({crates, ...}: {manifest.features.extra = builtins.attrNames crates;}));
    "a manifest change sees the platform it is for" =
      (manifestOf ({
        target,
        lib,
        ...
      }:
        lib.mkIf (target == "nowhere") {manifest.dependencies = lib.mkForce [];}))
      .target
      ? "memchr-2.8.3";

    "members share one build of a dependency" = (memchr "alpha").lib.drvPath == (memchr "beta").lib.drvPath;

    # alpha alone asks for no default features, and the hack adds them.
    "a member gets the features the hack unifies" = lib.elem "std" (memchr "alpha").features;

    # Features are resolved before crates exist, so taking the hack out of a
    # crate only removes the link.
    "a crate change keeps the unified features" = lib.elem "std" (memchrOf withoutHack "alpha").features;

    "emptying the hack undoes the unification" = (memchrOf disabled "alpha").features == [];
    "without the hack the members build different copies" =
      (memchrOf disabled "alpha").lib.drvPath != (memchrOf disabled "beta").lib.drvPath;

    "a member without the hack gets only its own features" = features alphaOnly {package = "alpha";} == [];
    "a member still on the hack keeps the unified features" = lib.elem "std" (features alphaOnly {package = "beta";});

    # Packages built together are resolved together, as under cargo.
    "a member without the hack built with one on it gets its features" =
      lib.elem "std" (features alphaOnly {workspace = true;});
  };

  checks = {
    alpha = prints "${workspace.build {package = "alpha";}}/bin/alpha" "Some(3)";
    beta = prints "${workspace.build {package = "beta";}}/bin/beta" "Some(2)";
    disabled = prints "${disabled.build {package = "alpha";}}/bin/alpha" "Some(3)";
    alpha-without-hack = prints "${alphaOnly.build {package = "alpha";}}/bin/alpha" "Some(3)";
  };

  oracle = [
    {arguments.packages = ["alpha"];}
    {arguments.packages = ["beta"];}
    {arguments.workspace = true;}
  ];
}
