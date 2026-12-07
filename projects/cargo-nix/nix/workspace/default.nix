# A workspace: Cargo.nix with settings, offering the commands and methods.
{
  lib,
  cargo-nix,
}: let
  inherit (import ../crate/names.nix {inherit lib;}) libTarget crateName targetTmpdir;
  inherit (import ./results.nix {inherit lib;}) nameOf join;
  inherit (import ./units.nix {inherit lib;}) unitsFor derivationsOf testsOf;
  inherit (import ./arguments.nix {inherit lib;}) derivationArguments;
  commands = import ../commands;
  crateOverrides = import ./crate-overrides.nix {inherit lib;};

  workspace = {
    data,
    # Where Cargo.nix comes from, for `cargoNixCheck`: `src` and `cargoNix`.
    generation,
    # The toolchain's platforms, from its options.
    toolchain,
    # The `crates` module.
    crates,
    remapMemberPaths,
    pipelining,
    coverage,
    profile,
    # The toolchain target this workspace builds for, null for the host.
    targetName ? null,
    # The evaluated workspace options, and a function from a module to the
    # workspace with it added. A workspace made inside cargo-nix has neither.
    config ? null,
    extendWith ? _: throw "cargo-nix: this workspace cannot be extended",
  }: let
    platform =
      if targetName == null
      then toolchain.host
      else
        toolchain.targets.${
          targetName
        } or (throw "cargo-nix: the toolchain has no target `${targetName}`. It has ${lib.concatStringsSep ", " (lib.attrNames toolchain.targets)}");

    # The manifests as this platform's crates module changes them.
    platformData = crateOverrides.manifests {
      inherit data platform;
      cratesModule = crates;
    };

    resolved = import ./resolved.nix {
      data = platformData;
      cratesModule = crates;
      inherit
        lib
        remapMemberPaths
        pipelining
        coverage
        ;
      inherit platform;
      defaultProfile = profile;
    };

    # What each command is given from this workspace.
    shared = {
      inherit
        lib
        resolved
        unitsFor
        derivationsOf
        testsOf
        join
        nameOf
        derivationArguments
        libTarget
        crateName
        targetTmpdir
        ;

      # The generator crate's helper binaries for the steps of a build that
      # they run, on the build machine.
      tools = cargo-nix.toolsFor toolchain.host.host.pkgs;

      coverageReport = import ../commands/coverage-report.nix {inherit lib;};
      # True when the workspace compiles its members instrumented.
      collectsCoverage = coverage;
      memberKeys = lib.attrValues data.members;
    };

    # What the workspace was made with, for its methods.
    settings = {
      inherit
        toolchain
        remapMemberPaths
        pipelining
        coverage
        profile
        ;
    };

    # A command's result offers `.override` as a nixpkgs package does: the
    # same command again with some of its arguments changed. Settings
    # change through `cargo.extend`.
    overridable = name: command: args:
      (command args).overrideAttrs (old: {
        passthru =
          (old.passthru or {})
          // {
            override = changes: overridable name command (args // changes);
          };
      });

    # The same workspace for another toolchain target.
    rebuild = changes:
      workspace (
        {
          inherit data generation crates targetName config extendWith;
        }
        // settings
        // changes
      );

    own =
      lib.mapAttrs overridable (commands shared)
      // {
        # The ways `test` can run its executables, documented in runners.nix.
        runners = import ./runners.nix {inherit lib;};
      }
      // import ./methods.nix {
        inherit
          lib
          cargo-nix
          generation
          settings
          rebuild
          extendWith
          resolved
          platform
          config
          targetName
          ;
        cargoData = data;
      };

    # A workspace made inside cargo-nix, such as std's, has no options and so
    # no added methods.
    added =
      if config == null
      then {}
      else config.methods;
    clashes = lib.attrNames (lib.intersectAttrs added own);
  in
    assert lib.assertMsg (clashes == []) "cargo-nix: `methods` adds ${lib.concatStringsSep ", " clashes}, which the workspace already has.";
      lib.fix (self: own // lib.mapAttrs (_: method: method self) added);
in
  workspace
