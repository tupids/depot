# Compiling for another platform: arm through an emulator, and musl, which
# runs on this machine.
{
  pkgs,
  lib,
  workspace,
  prints,
  fails,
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
  root = seen.toolchain.arm.crates {
    package = "app";
  };
  rootSeen = (seen.toolchain.arm.build {package = "app";}).bins.app.env.SEEN;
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
    "the crates module is told a target crate's triple and category" = rootSeen == "aarch64-unknown-linux-gnu regular";
    "the crates module is told a proc-macro's triple and that it is a host crate" = macros == "x86_64-unknown-linux-gnu host";
    "test refuses a platform it cannot run" = fails (workspace.toolchain.armNoRunner.test {
      package = "app";
    });
  };

  crossChecks = {
    binary = pkgs.runCommand "binary" {nativeBuildInputs = [pkgs.file];} ''
      file -L ${workspace.toolchain.arm.build {
        package = "app";
      }}/bin/app | grep -q aarch64
      touch $out
    '';
    tests = workspace.toolchain.arm.test {
      package = "app";
    };
    clippy = workspace.toolchain.arm.clippy {
      package = "app";
    };
  };
}
