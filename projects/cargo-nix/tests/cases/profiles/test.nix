# Cargo profiles from the manifest, and cargo's own defaults.
{
  pkgs,
  lib,
  workspace,
  prints,
  fails,
  ...
}: let
  app = profile:
    workspace.crates {
      package = "app";
      inherit profile;
    };
  dep = profile: (app profile).transitive."dep-0.1.0";
  build = profile:
    workspace.build {
      package = "app";
      inherit profile;
    };
  devByDefault = workspace.extend {profile = "dev";};
  binary = profile: (build profile).bins.app;
  has = flag: unit: lib.elem flag unit.rustcArgs;
  profiles = import ../../../nix/crate/profile.nix {inherit lib;};

  # The same tables as cargo's unit graph shows for `--profile layered2`.
  layered = name: isMember: isHost:
    profiles.settingsFor {
      profiles = {
        release.package.core.opt-level = 1;
        layered = {
          inherits = "release";
          package.itoa.debug = true;
          build-override.debug = true;
        };
        layered2 = {
          inherits = "layered";
          package.itoa.codegen-units = 3;
          build-override.codegen-units = 5;
        };
      };
      name = "layered2";
      package = {
        inherit name;
        version = "1.0.0";
      };
      inherit isMember isHost;
    };
in {
  facts = {
    "release optimises fully" = has "opt-level=3" (binary "release");
    "a package table reaches the package it names" = has "opt-level=1" (dep "release").lib;
    "a build script is not optimised by default" = has "opt-level=0" (app "release").buildScript.buildScriptBinary;
    "what a build script links is not optimised by default" =
      has "opt-level=0" (lib.head (app "release").buildDeps).crate.lib;
    "release has no overflow checks" = has "overflow-checks=off" (binary "release");
    "a custom profile sets what it names" = has "overflow-checks=on" (binary "checked");
    "a custom profile inherits a package table" = has "opt-level=1" (dep "checked").lib;
    "an unknown profile is refused" = fails (workspace.build {
      package = "app";
      profile = "nope";
    });

    # The call's profile, then the workspace's, then release.
    "a workspace's profile is the default" =
      (devByDefault.build {package = "app";}).drvPath == (build "dev").drvPath;
    "a call's profile wins over the workspace's" =
      (devByDefault.build {
        package = "app";
        profile = "release";
      }).drvPath
      == (build "release").drvPath;
    "without either, release" = (workspace.build {package = "app";}).drvPath == (build "release").drvPath;
    "a result's override changes the profile" =
      ((workspace.build {package = "app";}).override {profile = "dev";}).drvPath == (build "dev").drvPath;

    "an inherited package table adds to the parent's" =
      (layered "itoa" false false).debug == true && (layered "itoa" false false).codegen-units == 3;
    "an inherited build-override adds to the parent's" =
      (layered "macros" true true).debug == true && (layered "macros" true true).codegen-units == 5;
    "a package table two levels up still applies" = (layered "core" true false).opt-level == 1;
  };

  checks = {
    # The dev profile's binary carries debug info, which release strips.
    debug-info = pkgs.runCommand "debug-info" {nativeBuildInputs = [pkgs.binutils];} ''
      has_debug_info() {
        readelf --sections "$1/bin/app" | grep -q "\.debug_info"
      }

      has_debug_info ${build "dev"}
      ! has_debug_info ${build "release"}
      touch $out
    '';

    # What the build script is told about the profile, as under cargo.
    script-release = prints "${build "release"}/bin/app" "dep 7 release 3 false";
    script-dev = prints "${build "dev"}/bin/app" "dep 7 debug 0 true";

    panic-abort = pkgs.runCommand "panic-abort" {} ''
      ${build "tight"}/bin/crash || [[ $? == 134 ]]
      ${build "release"}/bin/crash || [[ $? == 101 ]]
      touch $out
    '';

    stripped = pkgs.runCommand "stripped" {nativeBuildInputs = [pkgs.binutils];} ''
      ! readelf --sections ${build "tight"}/bin/app | grep -q "\.symtab"
      readelf --sections ${build "release"}/bin/app | grep -q "\.symtab"
      touch $out
    '';

    split-debuginfo = pkgs.runCommand "split-debuginfo" {} ''
      test -e ${build "split"}/bin/app.dwp
      touch $out
    '';
  };

  # Features, compared with cargo's unit graph.
  oracle = [
    {
      arguments = {
        packages = ["app"];
      };
    }
  ];
}
