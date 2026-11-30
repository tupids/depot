# A `-sys` crate. Without a crates module its build script compiles the zlib it
# bundles. With one it finds nixpkgs' zlib through pkg-config.
{
  pkgs,
  lib,
  workspace,
  prints,
  ...
}: let
  bundled = workspace.build {package = "zapp";};
  system = (workspace.extend {crates = import ./crates.nix;}).build {package = "zapp";};
  libz = (workspace.crates {package = "zapp";}).transitive."libz-sys-1.1.33";
  optimised = level: unit: lib.elem "opt-level=${level}" unit.rustcArgs;
  needed = binary: ''patchelf --print-needed ${binary}/bin/zapp | grep -q "^libz\.so"'';
in {
  facts = {
    "a crate is compiled with the profile's optimisation" = optimised "3" libz.lib;

    # Cargo's default `build-override` for the release profile.
    "its build script is not optimised" = optimised "0" libz.buildScript.buildScriptBinary;

    "what its build script links is not optimised" = optimised "0" (lib.head libz.buildDeps).crate.lib;
  };

  checks = {
    bundled = prints "${bundled}/bin/zapp" "zlib 1";
    system = prints "${system}/bin/zapp" "zlib 1";

    links-system-zlib = pkgs.runCommand "links-system-zlib" {nativeBuildInputs = [pkgs.patchelf];} ''
      ${needed system}
      ! ${needed bundled}
      touch $out
    '';

    # Crates with build scripts are documented too, linking to each other.
    doc = pkgs.runCommand "doc" {} ''
      grep -rq 'href="../libc/' ${workspace.doc {package = "zapp";}}/libz_sys/
      touch $out
    '';
  };

  # Features, compared with cargo's unit graph.
  oracle = [
    {
      arguments = {
        packages = ["zapp"];
      };
    }
    {
      arguments = {
        packages = ["zapp"];
        tests = true;
      };
    }
  ];
}
