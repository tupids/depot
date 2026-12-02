# A default.nix used without the flake imports this for the `workspace` set that flake.nix passes to
# every module. Each module's `outPath` is its folder, so `import workspace.<name> { ... }` reads
# that module's default.nix.
{
  top,
  lib,
}:
((import ./modules.nix {inherit lib;}).modules top).byName
