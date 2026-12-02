# Compares cargo-nix with cargo itself, one call per check. Cargo's side is
# its unit graph, which a derivation writes by running cargo offline against
# the case's manifests. The check reads it while it builds, so nothing is
# imported from a build during evaluation.
{
  pkgs,
  lib,
  cargo-nix,
  # The other architecture's package set, which the cross comparisons build for.
  crossPkgs,
}: let
  hostTriple = pkgs.stdenv.hostPlatform.rust.rustcTarget;

  # `cargo <arguments> --unit-graph`, as JSON. Cargo only reads manifests for
  # it, so the case's skeleton keeps code edits from rerunning it.
  unitGraph = source: arguments: rustflags:
    pkgs.runCommand "unit-graph.json"
    {
      nativeBuildInputs = [
        pkgs.cargo
        pkgs.rustc
      ];
      vendor = pkgs.rustPlatform.importCargoLock {
        lockFile = source + "/Cargo.lock";
        allowBuiltinFetchGit = true;
      };
      skeleton = cargo-nix.cleanMetadataSource {
        inherit pkgs;
        src = source;
      };
      # `--unit-graph` is unstable.
      RUSTC_BOOTSTRAP = "1";
      RUSTFLAGS = lib.concatStringsSep " " rustflags;
    }
    ''
      # The vendor directory's cargo configuration names it by this
      # relative path.
      ln -s $vendor cargo-vendor-dir
      mkdir .cargo
      cp $vendor/.cargo/config.toml .cargo/config.toml
      export CARGO_HOME=$PWD/.cargo

      cp -r $skeleton workspace
      chmod -R u+w workspace
      cd workspace
      cargo ${lib.escapeShellArgs arguments} --offline --locked --unit-graph -Z unstable-options > $out
    '';

  # A check that cargo's answer, read from its unit graph with `filter`,
  # equals cargo-nix's.
  compare = graph: filter: expected:
    pkgs.runCommand "compare"
    {
      nativeBuildInputs = [pkgs.jq];
      inherit graph filter;
      expected = builtins.toJSON expected;
      passAsFile = [
        "filter"
        "expected"
      ];
    }
    ''
      jq -S --from-file "$filterPath" "$graph" > cargo.json
      jq -S . "$expectedPath" > cargo-nix.json
      diff -u --label cargo --label cargo-nix cargo.json cargo-nix.json
      touch $out
    '';

  # The `name-version` key Cargo.nix uses, from a package id. Ids end in
  # `#name@version`, or in `#version` after a path or URL that ends in the
  # name. A git URL keeps its query.
  packageKey = ''
    def name_and_version:
      split("#") as $id
      | if ($id[1] | contains("@")) then $id[1] | split("@")
        else [($id[0] | split("?")[0] | split("/") | last), $id[1]] end;
  '';

  # Flags of a cargo command line, as arguments of the Nix function. A flag
  # that takes a name collects its names in a list.
  switches = {
    "--lib" = "lib";
    "--bins" = "bins";
    "--tests" = "tests";
    "--benches" = "benches";
    "--examples" = "examples";
    "--all-targets" = "allTargets";
    "--workspace" = "workspace";
    "--all-features" = "allFeatures";
  };
  named = {
    "--bin" = "bins";
    "--test" = "tests";
    "--bench" = "benches";
    "--example" = "examples";
    "-p" = "packages";
    "--exclude" = "exclude";
  };
  toArguments = flags:
    if flags == []
    then {}
    else let
      flag = lib.head flags;
      value = lib.elemAt flags 1;
      rest = toArguments (lib.drop (
          if switches ? ${flag}
          then 1
          else 2
        )
        flags);
    in
      if switches ? ${flag}
      then rest // {${switches.${flag}} = true;}
      else if named ? ${flag}
      then rest // {${named.${flag}} = [value] ++ rest.${named.${flag}} or [];}
      else if flag == "--features"
      then rest // {features = lib.splitString "," value;}
      else throw "compare: unknown flag ${flag}";
in {
  # The features every built package gets, on each side, for a `build` with
  # `arguments`. `cross` builds for the other architecture.
  oracle = {
    source,
    workspace,
    arguments,
    cross ? false,
    # Runs cargo with `--release`. Features do not depend on the profile,
    # which this checks.
    release ? false,
    # Given to cargo as RUSTFLAGS and to cargo-nix's toolchain, since cargo
    # matches dependency tables against the cfg they change.
    rustflags ? [],
  }: let
    cargoArguments =
      [
        "build"
        "--target"
        (
          if cross
          then crossPkgs.stdenv.hostPlatform.rust.rustcTarget
          else hostTriple
        )
      ]
      ++ (
        if arguments.workspace or false
        then ["--workspace"]
        else
          lib.concatMap (package: [
            "-p"
            package
          ]) (arguments.packages or [])
      )
      ++ lib.optional (arguments.tests or false) "--tests"
      ++ lib.optional (arguments.allFeatures or false) "--all-features"
      ++ lib.optional release "--release"
      ++ lib.optionals (arguments ? features) [
        "--features"
        (lib.concatStringsSep "," arguments.features)
      ];
    toolchain = {
      inherit pkgs;
      host = {inherit rustflags;};
      targets.arm = {
        triple = crossPkgs.stdenv.hostPlatform.rust.rustcTarget;
        pkgs = crossPkgs;
        inherit rustflags;
      };
    };
    configured = workspace.extend {toolchain = lib.mkForce toolchain;};
    resolution =
      (
        if cross
        then configured.toolchain.arm
        else configured
      ).resolve
      arguments;
  in
    # A unit with a platform is built for the target. One without is built for
    # the host: a build script, a proc-macro, or something below one.
    compare (unitGraph source cargoArguments rustflags) ''
      ${packageKey}
      [ .units[]
        | select(.mode == "build" or .mode == "test")
        | select(.target.kind[0] != "custom-build")
        | { category: (if .platform == null then "host" else "target" end),
            key: (.pkg_id | name_and_version | join("-")),
            features: (.features | sort) } ]
      | group_by(.category)
      | map({ (.[0].category): (map({ (.key): .features }) | add) })
      | add
    '' (lib.filterAttrs (_: packages: packages != {}) resolution);

  # The cargo targets a command selects, read from the roots of cargo's unit
  # graph. Doctests are their own kind of unit and left out.
  selection = {
    source,
    workspace,
    verb,
    flags,
  }: let
    selected = (workspace.${verb} (toArguments flags)).packages;
    # A check compiles every unit the same way, so cargo calls them all
    # `check`.
    modeOf = mode:
      if verb == "check"
      then "check"
      else mode;
    ofPackage = package: units: let
      group = kind: mode: attribute:
        map (name: "${package}:${kind}:${name}:${modeOf mode}") (lib.attrNames units.${attribute});
    in
      lib.optional (units.lib != null) "${package}:lib:${modeOf "build"}"
      ++ lib.optional (units.libTest != null) "${package}:lib:${modeOf "test"}"
      ++ group "bin" "build" "bins"
      ++ group "bin" "test" "binTests"
      ++ group "test" "test" "tests"
      ++ group "bench" "test" "benches"
      ++ group "example" "build" "examples"
      ++ group "example" "test" "exampleTests";
  in
    compare (unitGraph source ([verb] ++ flags) []) ''
      ${packageKey}
      . as $graph
      | [ $graph.roots[] | $graph.units[.] | select(.mode != "doctest")
          | (.pkg_id | name_and_version | .[0]) + ":"
            + (if (.target.kind[0] | IN("bin", "test", "bench", "example"))
               then "\(.target.kind[0]):\(.target.name)" else "lib" end)
            # A benchmark is a test harness run with `--bench`.
            + ":" + (if .mode == "bench" then "test" else .mode end) ]
      | sort
    '' (lib.sort lib.lessThan (lib.concatLists (lib.mapAttrsToList ofPackage selected)));
}
