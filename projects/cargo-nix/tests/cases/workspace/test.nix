# Selecting packages: one, several, or the whole workspace.
{
  lib,
  cargo-nix,
  toolchain,
  source,
  workspace,
  prints,
  fails,
  ...
}: let
  together = workspace.build {
    packages = [
      "front"
      "back"
    ];
    features = ["front/loud"];
  };
  flagged = build: lib.elem "feature=\"loud\"" build.lib.rustcArgs;
in {
  facts = {
    "packages selected together are resolved together" = flagged together.packages.back;

    "a package selected alone gets only its own features" = !flagged (workspace.build {package = "back";});

    "a call for several packages offers each" =
      lib.attrNames together.packages
      == [
        "back"
        "front"
      ];

    "a filtered workspace source builds a member as the plain path does" =
      ((cargo-nix.fromCargoLock {
        src = lib.fileset.toSource {
          root = source;
          fileset = source;
        };
        cargoNix = source + "/Cargo.nix";
        inherit toolchain;
      }).build {package = "back";}).drvPath
      == (workspace.build {package = "back";}).drvPath;

    "exclude leaves a member out" =
      lib.attrNames
      (workspace.build {
        workspace = true;
        exclude = ["front"];
      }).packages
      == ["back"];

    "package and packages together are refused" = fails (
      workspace.build {
        package = "front";
        packages = ["back"];
      }
    );

    "exclude without workspace is refused" = fails (
      workspace.build {
        package = "front";
        exclude = ["back"];
      }
    );

    "excluding an unknown member is refused" = fails (
      workspace.build {
        workspace = true;
        exclude = ["nope"];
      }
    );

    "a bin no selected package has is refused" = fails (
      workspace.build {
        workspace = true;
        bins = ["nope"];
      }
    );

    "a feature no selected package has is refused" = fails (
      workspace.build {
        workspace = true;
        features = ["nope"];
      }
    );

    "an unknown member is refused" = fails (workspace.build {package = "nope";});
  };

  checks = {
    all = prints "ls ${workspace.build {workspace = true;}}/bin" "front";
    loud = prints "${
      workspace.build {
        package = "front";
        features = ["loud"];
      }
    }/bin/front" "BACK";
    tests = workspace.test {workspace = true;};
  };

  # Features, compared with cargo's unit graph.
  oracle = [
    {
      arguments = {
        packages = ["front" "back"];
      };
    }
    {
      arguments = {
        packages = ["front" "back"];
        features = ["loud"];
      };
    }
    {
      arguments = {
        packages = ["front" "back"];
        features = ["front/loud"];
      };
    }
    {
      arguments = {
        packages = ["front" "back"];
        features = ["back/loud"];
      };
    }
  ];

  # Targets, compared with the roots of cargo's unit graph.
  selection = [
    "build -p front -p back"
    "build -p front -p back --lib"
    "build -p front -p back --features loud"
    "build --workspace"
    "build --workspace --exclude front"
    "build --workspace --tests"
    "build --workspace --all-targets"
    "test -p front -p back"
    "test --workspace"
  ];
}
