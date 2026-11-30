# Every directory in cases/ is one small workspace and a test.nix about one
# subject. Its checks are named `<case>-<check>`, and each case with a
# Cargo.lock also gets `<case>-is-current`.
#
# A test.nix returns any of:
#   facts         evaluation-time booleans, all of which must hold
#   checks        derivations that build only when what they test holds
#   crossFacts    facts about cross compilation, checked only on x86_64-linux
#   crossChecks   checks about cross compilation, built only on x86_64-linux
#                 and named `<case>-cross-<check>`
#   oracle        `resolve` arguments whose features must equal cargo's, each
#                 `{ arguments; cross ? false; release ? false; rustflags ? []; }`
#   selection     cargo command lines, such as "test --lib", whose targets
#                 must equal cargo's. Without `-p` or `--workspace` they are
#                 about `mainPackage`, or with none given about the default
#                 members.
#   mainPackage   the package a selection line without `-p` or `--workspace`
#                 is about
{
  pkgs,
  cargo-nix,
  rust-overlay,
}: let
  inherit (pkgs) lib;

  cross = pkgs.pkgsCross.aarch64-multiplatform;
  armRunner = cross.stdenv.hostPlatform.emulator pkgs;

  # Every case builds natively, and for these targets through
  # `workspace.toolchain.<name>`.
  toolchain = {
    inherit pkgs;
    targets = {
      arm = {
        triple = cross.stdenv.hostPlatform.rust.rustcTarget;
        pkgs = cross;
        runner = armRunner;
      };
      armNoRunner = {
        triple = cross.stdenv.hostPlatform.rust.rustcTarget;
        pkgs = cross;
      };
      musl = {
        triple = pkgs.pkgsCross.musl64.stdenv.hostPlatform.rust.rustcTarget;
        pkgs = pkgs.pkgsCross.musl64;
      };
    };
  };

  # The generator's own workspace, which is tested like the cases.
  tool = cargo-nix.fromCargoLock {
    src = ../cargo-nix;
    cargoNix = ../cargo-nix/Cargo.nix;
    inherit toolchain;
  };
  isCrossHost = pkgs.stdenv.hostPlatform.system == "x86_64-linux";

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
    crossPkgs = cross;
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
            ++ lib.optional cross "aarch64"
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
        rust-overlay
        toolchain
        armRunner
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
    );
  };

  cases = map load (
    lib.attrNames (lib.filterAttrs (_: type: type == "directory") (builtins.readDir ./cases))
  );
  facts = lib.foldl' (all: case: all // case.facts) {} cases;
  failed = lib.attrNames (lib.filterAttrs (_: holds: !holds) facts);
in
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
