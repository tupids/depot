# A member inside another member's directory is a package of its own, so the
# outer one's source leaves it out, as cargo's packaging does.
{
  lib,
  cargo-nix,
  source,
  workspace,
  prints,
  ...
}: let
  outer = workspace.crates {package = "outer";};
  inner = outer.transitive."inner-0.1.0";
in {
  facts = {
    "the outer crate's source leaves the nested crate out" = !builtins.pathExists "${outer.src}/inner";
    "the outer crate's source keeps its own files" = builtins.pathExists "${outer.src}/src/main.rs";
    "the nested crate's source is its own directory" = builtins.pathExists "${inner.src}/src/lib.rs";
    "cleanRustSource leaves a nested crate out" =
      lib.fileset.toList (lib.fileset.fromSource (cargo-nix.cleanRustSource (source + "/outer")))
      == [
        (source + "/outer/Cargo.toml")
        (source + "/outer/src/main.rs")
      ];
  };

  checks.runs = prints "${workspace.build {package = "outer";}}/bin/outer" "inner";
}
