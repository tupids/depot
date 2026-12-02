# A workspace proc-macro, built for the build machine.
{
  pkgs,
  lib,
  cargo-nix,
  source,
  workspace,
  prints,
  ...
}: let
  # The host compiles every platform's build scripts and proc-macros with
  # its own settings. A target's settings stay on its own crates.
  configured = settings:
    cargo-nix.fromCargoLock {
      src = source;
      cargoNix = source + "/Cargo.nix";
      toolchain = {inherit pkgs;} // settings;
    };
  hostTriple = pkgs.stdenv.hostPlatform.rust.rustcTarget;
  flagged =
    (configured {
      host.rustflags = ["--cfg" "host_only"];
      targets.same = {
        triple = hostTriple;
        rustflags = ["--cfg" "target_only"];
      };
    }).toolchain.same;
  macros = (lib.findFirst (extern: extern.name == "macros") null (flagged.crates {package = "app";}).deps).crate;
  hasFlag = flag: unit: lib.elem flag unit.rustcArgs;

  # The same settings on the host and on a target with its triple.
  twin = configured {
    host.rustflags = ["--cfg" "shared"];
    targets.same = {
      triple = hostTriple;
      inherit pkgs;
      rustflags = ["--cfg" "shared"];
    };
  };
  drvs = result: lib.mapAttrs (_: unit: unit.drvPath) result.bins;
in {
  facts = {
    "a proc-macro is built for the host" = (workspace.resolve {package = "app";}).host ? "macros-0.1.0";
    "a target's flags reach its crates" = hasFlag "target_only" (flagged.build {package = "app";}).bins.app;
    "a target's flags stay off its proc-macros" = !hasFlag "target_only" macros.lib;
    "the host's flags reach a target's proc-macros" = hasFlag "host_only" macros.lib;
    "a target matching the host builds what the host builds" =
      drvs (twin.build {package = "app";}) == drvs (twin.toolchain.same.build {package = "app";});
  };

  checks = {
    runs = prints "${workspace.build {package = "app";}}/bin/app" "42";
    tests = workspace.test {workspace = true;};
    doctests = workspace.test {
      package = "macros";
      doc = true;
    };
  };

  # The proc-macro's tests are built for this machine, so they run without
  # the emulator.
  crossChecks.tests = workspace.toolchain.cross.test {
    workspace = true;
  };

  # Features, compared with cargo's unit graph.
  oracle = [
    {
      arguments = {
        packages = ["app"];
      };
    }
    {
      arguments = {
        packages = ["macros"];
        tests = true;
      };
    }
    {
      arguments = {
        workspace = true;
        tests = true;
      };
    }
  ];
}
