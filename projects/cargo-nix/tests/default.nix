# Every directory in cases/ is one small workspace and a test.nix about one
# subject. Its checks are named `<case>-<check>`, and each case with a
# Cargo.lock also gets `<case>-is-current`.
#
# A test.nix returns any of:
#   facts         evaluation-time booleans, all of which must hold
#   checks        derivations that build only when what they test holds
#   ifdChecks     checks that build something during evaluation. Each is built
#                 by a nix inside a build of its own, through `inBuild`.
#   crossFacts    facts about compiling for the other architecture, aarch64 on
#                 x86_64 and x86_64 on aarch64
#   crossChecks   checks about the same, named `<case>-cross-<check>`
#   oracle        `resolve` arguments whose features must equal cargo's, each
#                 `{ arguments; cross ? false; release ? false; rustflags ? []; }`
#   selection     cargo command lines, such as "test --lib", whose targets
#                 must equal cargo's. Without `-p` or `--workspace` they are
#                 about `mainPackage`, or with none given about the default
#                 members.
#   mainPackage   the package a selection line without `-p` or `--workspace`
#                 is about
# `inBuild <check>` builds the `ifdChecks` entry named `<check>`. Without it, as
# the nix inside that build calls this file, the result is the `ifdChecks`
# themselves, and the facts are not evaluated, since some of them fetch.
{
  pkgs,
  cargo-nix,
  inBuild ? null,
}: let
  inherit (pkgs) lib;

  onArm = pkgs.stdenv.hostPlatform.isAarch64;
  cross =
    if onArm
    then pkgs.pkgsCross.gnu64
    else pkgs.pkgsCross.aarch64-multiplatform;
  # musl for the machine's own architecture, so the tests can run what it builds.
  musl =
    if onArm
    then pkgs.pkgsCross.aarch64-multiplatform-musl
    else pkgs.pkgsCross.musl64;
  crossRunner = cross.stdenv.hostPlatform.emulator pkgs;

  # Every case builds natively, and for these targets through
  # `workspace.toolchain.<name>`.
  toolchain = {
    inherit pkgs;
    targets = {
      cross = {
        triple = cross.stdenv.hostPlatform.rust.rustcTarget;
        pkgs = cross;
        runner = crossRunner;
      };
      crossNoRunner = {
        triple = cross.stdenv.hostPlatform.rust.rustcTarget;
        pkgs = cross;
      };
      musl = {
        triple = musl.stdenv.hostPlatform.rust.rustcTarget;
        pkgs = musl;
      };
    };
  };

  # The generator's own workspace, which is tested like the cases.
  tool = cargo-nix.fromCargoLock {
    src = ../cargo-nix;
    cargoNix = ../cargo-nix/Cargo.nix;
    inherit toolchain;
  };
  isCrossHost = pkgs.stdenv.hostPlatform.isLinux;
  hostTriple = pkgs.stdenv.hostPlatform.rust.rustcTarget;
  crossTriple = cross.stdenv.hostPlatform.rust.rustcTarget;
  crossArch = cross.stdenv.hostPlatform.parsed.cpu.name;
  # `load` has a `cross` of its own.
  crossPkgs = cross;

  # Runs a command and compares what it prints.
  prints = command: expected:
    pkgs.runCommand "prints" {} ''
      actual=$(${command})
      if [[ $actual != ${lib.escapeShellArg expected} ]]; then
        echo "expected: ${expected}"
        echo "actual:   $actual"
        exit 1
      fi

      touch $out
    '';

  # True when evaluating the value throws, as a refused call does.
  fails = value:
    !(builtins.tryEval (
      if lib.isDerivation value
      then value.drvPath
      else builtins.deepSeq value value
    ))
    .success;

  compare = import ./compare.nix {
    inherit
      pkgs
      lib
      cargo-nix
      ;
    inherit crossPkgs;
  };

  # A check name from the words of a command line or a list of names.
  slug = words:
    lib.replaceStrings ["/" ","] ["." "+"] (
      lib.concatStringsSep "-" (map (word: lib.removePrefix "-" (lib.removePrefix "--" word)) words)
    );

  oracleChecks = source: workspace: entries:
    lib.listToAttrs (
      map (
        {
          arguments,
          cross ? false,
          release ? false,
          rustflags ? [],
        }:
          lib.nameValuePair
          (slug (
            [
              "oracle"
              (
                if arguments.workspace or false
                then "workspace"
                else if arguments ? packages
                then lib.concatStringsSep "+" arguments.packages
                else "default"
              )
            ]
            ++ lib.optional (arguments.tests or false) "tests"
            ++ lib.optional (arguments.allFeatures or false) "all-features"
            ++ lib.optional (arguments ? features) (lib.concatStringsSep "+" arguments.features)
            ++ lib.optional cross crossArch
            ++ lib.optional release "release"
            ++ lib.optionals (rustflags != []) (["rustflags"] ++ map (flag: lib.replaceStrings ["\"" "="] ["" "-"] flag) rustflags)
          ))
          (
            compare.oracle {
              inherit
                source
                workspace
                arguments
                cross
                release
                rustflags
                ;
            }
          )
      ) (lib.filter (entry: isCrossHost || !(entry.cross or false)) entries)
    );

  selectionChecks = source: workspace: mainPackage: lines:
    lib.listToAttrs (
      map (
        line: let
          words = lib.filter (word: word != "") (lib.splitString " " line);
          flags = lib.tail words;
          selects = mainPackage == null || lib.elem "-p" flags || lib.elem "--workspace" flags;
        in
          lib.nameValuePair (slug (["selection"] ++ words)) (
            compare.selection {
              inherit source workspace;
              verb = lib.head words;
              flags =
                lib.optionals (!selects) [
                  "-p"
                  mainPackage
                ]
                ++ flags;
            }
          )
      )
      lines
    );

  load = name: let
    source = ./cases + "/${name}";
    workspace = cargo-nix.fromCargoLock {
      src = source;
      cargoNix = source + "/Cargo.nix";
      inherit toolchain;
    };
    # The platforms a toolchain module makes, for facts about them.
    platformsOf = module: let
      configured = cargo-nix.fromCargoLock {
        src = source;
        cargoNix = source + "/Cargo.nix";
        toolchain = module;
      };
    in {
      host = configured.platform;
      targets = lib.mapAttrs (_: target: target.platform) configured.toolchain;
    };
    case = import (source + "/test.nix") {
      inherit
        pkgs
        lib
        cargo-nix
        toolchain
        crossRunner
        onArm
        hostTriple
        crossTriple
        crossPkgs
        prints
        fails
        source
        workspace
        platformsOf
        ;
    };
    prefixed = lib.mapAttrs' (check: lib.nameValuePair "${name}-${check}");
    described = lib.mapAttrs' (fact: lib.nameValuePair "${name}: ${fact}");
    cross = isCrossHost;
  in {
    facts = described (case.facts or {} // lib.optionalAttrs cross (case.crossFacts or {}));
    checks = prefixed (
      case.checks or {}
      # Named apart, since a case often has a native check of the same name.
      // lib.optionalAttrs cross (lib.mapAttrs' (check: lib.nameValuePair "cross-${check}") (case.crossChecks or {}))
      // oracleChecks source workspace (case.oracle or [])
      // selectionChecks source workspace (case.mainPackage or null) (case.selection or [])
      // lib.optionalAttrs (builtins.pathExists (source + "/Cargo.lock")) {
        is-current = workspace.cargoNixCheck;
      }
      // lib.optionalAttrs (inBuild != null) (lib.mapAttrs (check: _: inBuild "${name}-${check}") (case.ifdChecks or {}))
    );
    ifdChecks = prefixed (case.ifdChecks or {});
  };

  cases = map load (
    lib.attrNames (lib.filterAttrs (_: type: type == "directory") (builtins.readDir ./cases))
  );
  facts = lib.foldl' (all: case: all // case.facts) {} cases;
  failed = lib.attrNames (lib.filterAttrs (_: holds: !holds) facts);
in
  if inBuild == null
  then lib.foldl' (all: case: all // case.ifdChecks) {} cases
  else
    assert lib.assertMsg (failed == []) "cargo-nix tests:\n  ${lib.concatStringsSep "\n  " failed}";
      lib.foldl' (
        all: case: let
          clashing = lib.attrNames (lib.intersectAttrs all case.checks);
        in
          assert lib.assertMsg (clashing == []) "cargo-nix tests: two checks are named ${lib.head clashing}";
            all // case.checks
      ) (
        lib.mapAttrs' (check: lib.nameValuePair "cargo-nix-${check}") (
          oracleChecks ../cargo-nix
          tool
          [
            {arguments.packages = ["cargo-nix"];}
            {
              arguments = {
                packages = ["cargo-nix"];
                tests = true;
              };
            }
          ]
        )
      )
      cases
