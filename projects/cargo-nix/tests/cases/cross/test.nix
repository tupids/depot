# Compiling for another platform: the other architecture through an emulator,
# and musl, which runs on this machine.
{
  pkgs,
  lib,
  workspace,
  prints,
  fails,
  onArm,
  hostTriple,
  crossTriple,
  ...
}: let
  # Records what the crates module is told about each crate it changes.
  seen = workspace.extend {
    crates = {
      triple,
      category,
      ...
    }:
      lib.genAttrs ["app" "macros"] (_: {
        default.env.SEEN = "${triple} ${category}";
      });
  };
  root = seen.toolchain.cross.crates {
    package = "app";
  };
  rootSeen = (seen.toolchain.cross.build {package = "app";}).bins.app.env.SEEN;
  macros = (lib.findFirst (extern: extern.name == "macros") null root.deps).crate.env.SEEN;
in {
  checks = {
    musl = prints "${workspace.toolchain.musl.build {
      package = "app";
    }}/bin/app" "42";
    musl-tests = workspace.toolchain.musl.test {
      workspace = true;
    };
  };

  crossFacts = {
    "the crates module is told a target crate's triple and category" = rootSeen == "${crossTriple} regular";
    "the crates module is told a proc-macro's triple and that it is a host crate" = macros == "${hostTriple} host";
    "test refuses a platform it cannot run" = fails (workspace.toolchain.crossNoRunner.test {
      package = "app";
    });
  };

  crossChecks = {
    binary = pkgs.runCommand "binary" {nativeBuildInputs = [pkgs.file];} ''
      file -L ${workspace.toolchain.cross.build {
        package = "app";
      }}/bin/app | grep -q ${
        # As `file` names the architecture.
        if onArm
        then "x86-64"
        else "aarch64"
      }
      touch $out
    '';
    tests = workspace.toolchain.cross.test {
      package = "app";
    };
    clippy = workspace.toolchain.cross.clippy {
      package = "app";
    };
  };
}
