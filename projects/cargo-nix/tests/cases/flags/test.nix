# Extra rustc and rustdoc arguments, for a toolchain or for one crate.
{
  pkgs,
  lib,
  cargo-nix,
  source,
  workspace,
  ...
}: let
  withToolchain = settings:
    cargo-nix.fromCargoLock {
      src = source;
      cargoNix = source + "/Cargo.nix";
      toolchain = {inherit pkgs;} // settings;
    };
  rustc = workspace: (workspace.crates {package = "app";});
  docUnit = workspace: arguments: prefix:
    lib.findFirst (unit: lib.hasPrefix prefix unit.name) null
    (workspace.doc ({package = "app";} // arguments)).units;
  hasFlag = flag: unit: lib.elem flag unit.rustcArgs;

  everywhere = withToolchain {host.rustflags = ["--cfg" "everywhere"];};
  onlyDep = workspace.extend {crates.dep.default.rustflags = ["--cfg" "only_dep"];};
  docsEverywhere = withToolchain {host.rustdocflags = ["--no-defaults"];};
  docsOnlyDep = workspace.extend {crates.dep.default.rustdocflags = ["--no-defaults"];};
in {
  facts = {
    # The declarations cargo passes, as `cargo build -v` shows them.
    "every compile declares test, docsrs and the features" =
      hasFlag "cfg(docsrs,test)" (rustc workspace).lib && hasFlag "cfg(feature, values())" (rustc workspace).lib;
    "toolchain rustflags reach every crate" =
      hasFlag "everywhere" (rustc everywhere).lib && hasFlag "everywhere" (rustc everywhere).transitive."dep-0.1.0".lib;
    "one crate's rustflags reach only it" =
      hasFlag "only_dep" (rustc onlyDep).transitive."dep-0.1.0".lib && !hasFlag "only_dep" (rustc onlyDep).lib;
    "toolchain rustdocflags reach every crate" =
      hasFlag "--no-defaults" (docUnit docsEverywhere {} "app") && hasFlag "--no-defaults" (docUnit docsEverywhere {} "dep");
    "one crate's rustdocflags reach only it" =
      hasFlag "--no-defaults" (docUnit docsOnlyDep {} "dep") && !hasFlag "--no-defaults" (docUnit docsOnlyDep {} "app");
    "rustdocflags leave the compiled crate alone" =
      (rustc docsOnlyDep).transitive."dep-0.1.0".lib.drvPath == (rustc workspace).transitive."dep-0.1.0".lib.drvPath;
    "doc flags reach only the selected package" = let
      unit = docUnit workspace {flags = ["--document-private-items"];};
    in
      hasFlag "--document-private-items" (unit "app-0.1.0-lib") && !hasFlag "--document-private-items" (unit "dep");
  };
}
