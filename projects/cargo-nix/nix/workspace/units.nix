# The derivations a call selects in each package, one per cargo target.
{lib}: let
  inherit (import ./arguments.nix {inherit lib;}) targetFlags;
  inherit (import ../crate/names.nix {inherit lib;}) libTarget;
in rec {
  # The cargo targets a call selects, the way the cargo subcommand named by
  # `verb` ("build", "check", "clippy" or "test") selects them for the same flags.
  # The result groups one derivation per target:
  #   lib, bins, examples       built normally
  #   libTest, binTests         the unit tests inside the lib and the bins
  #   tests, benches            integration tests and benches
  #   exampleTests              examples compiled as tests
  #   doctest                   the lib's documentation tests
  unitsOf = {
    crate,
    verb,
    args,
    clippy ? null,
    # The directory holding the clippy.toml every clippy unit reads, or null.
    clippyConfig ? null,
    # True checks every unit with rustc, as `cargo check`.
    check ? false,
    # `cargo-nix-doctest`, which compiles doctests. Without it there are
    # none.
    tool ? null,
    # True when several packages are selected. `checkSelection` then checks
    # names across all of them.
    lenient ? false,
  }: let
    inherit (crate) package features;
    notBoolean = lib.filter (flag: args ? ${flag} && !lib.isBool args.${flag}) [
      "lib"
      "allTargets"
      "doc"
    ];

    # Cargo runs doctests when no target is chosen, and `--doc` runs them
    # alone. Only a lib that Rust code can link has any.
    doctested =
      tool
      != null
      && library != null
      && (library.doctest or true)
      && (!explicit || (args.doc or false))
      && lib.any (type: lib.elem type library.crate_types) [
        "lib"
        "rlib"
        "proc-macro"
      ];
    explicit = lib.any (flag: args ? ${flag}) targetFlags;
    everything = args.allTargets or false;

    # `true` is cargo's plural flag. Anything else is a list of names.
    all = flag:
      if explicit
      then everything || (args.${flag} or false) == true
      else lib.elem flag defaults;
    named = flag: lib.optionals (!lib.isBool (args.${flag} or false)) (lib.toList args.${flag});

    # What cargo does when given no target flag at all.
    defaults =
      if verb == "test"
      then [
        "lib"
        "bins"
        "tests"
        "examples"
      ]
      else [
        "lib"
        "bins"
      ];

    ofKind = kind: lib.filter (target: target.kind == kind) package.targets;
    library = libTarget package;
    enabled = target: lib.all (feature: lib.elem feature features) (target.required_features or []);
    tested = target: target.test or true;
    benched = target:
      target.bench or (lib.elem target.kind [
        "lib"
        "bin"
        "bench"
      ]);

    # The targets of a kind picked by name, plus every one of them that
    # `every` accepts.
    pick = {
      kind,
      flag,
      every ? (_: false),
    }: let
      available = ofKind kind;
      names = map (target: target.name) available;
      wanted = named flag;
      missing = lib.subtractLists names wanted;
      byName = lib.filter (target: lib.elem target.name wanted) available;
      disabled = lib.filter (target: !enabled target) byName;
    in
      assert lib.assertMsg (lenient || missing == [])
      "cargo-nix: `${package.name}` has no ${kind} target named ${lib.concatStringsSep ", " missing}. It has: ${lib.concatStringsSep ", " names}";
      # Cargo refuses a named target whose required features are off, and
      # skips it otherwise.
      assert lib.assertMsg (disabled == [])
      "cargo-nix: the ${kind} target `${(lib.head disabled).name}` of `${package.name}` requires the features ${lib.concatStringsSep ", " (lib.head disabled).required_features}. Pass them in `features`.";
        byName
        ++ lib.filter (target: !lib.elem target.name wanted && enabled target && every target) available;

    # `cargo test` compiles the lib and the bins it is given as tests.
    # `--tests` and `--benches` do that for every target marked for it.
    selfTested = target: (all "tests" && tested target) || (all "benches" && benched target);
    plain = verb != "test";

    units = test: targets:
      lib.listToAttrs (
        map (
          target:
            lib.nameValuePair target.name (
              crate.unit {
                inherit
                  target
                  test
                  clippy
                  clippyConfig
                  check
                  ;
              }
            )
        )
        targets
      );

    bins = pick {
      kind = "bin";
      flag = "bins";
      every = _: all "bins";
    };

    examples = pick {
      kind = "example";
      flag = "examples";
      every = _: all "examples";
    };

    # `cargo test` only builds examples when left to its defaults. Asked
    # for them by flag, it compiles and runs them as tests.
    examplesTested = verb == "test" && explicit;
  in
    assert lib.assertMsg (notBoolean == []) "cargo-nix: `${lib.head notBoolean}` takes true or false";
    assert lib.assertMsg (
      lenient || !(args.lib or false) || library != null
    ) "cargo-nix: `${package.name}` has no lib target";
    # Only a lib has doctests, and cargo refuses `--doc` without one.
    assert lib.assertMsg (
      lenient || !(args.doc or false) || library != null
    ) "cargo-nix: `${package.name}` has no lib target, so `doc = true` has no doctests to run";
    assert lib.assertMsg (
      verb == "test" || !(args ? doc)
    ) "cargo-nix: `doc` selects doctests, which only `test` and `nextest` run";
    assert lib.assertMsg (
      !(args.doc or false) || lib.all (flag: flag == "doc" || !(args ? ${flag})) targetFlags
    ) "cargo-nix: `doc` cannot be combined with another target flag, as with cargo's `--doc`"; {
      lib =
        if library == null || !(plain && all "lib")
        then null
        else if clippy == null && !check
        then crate.lib
        else
          crate.unit {
            target = library;
            inherit clippy clippyConfig check;
          };

      # A target's `test = false` only keeps it out of a plain `cargo test`.
      # Asked for by flag, it is tested anyway.
      libTest =
        if library != null && ((!plain && all "lib" && (explicit || tested library)) || selfTested library)
        then
          crate.unit {
            target = library;
            test = true;
            inherit clippy clippyConfig check;
          }
        else null;

      bins = units false (lib.optionals plain bins);

      binTests = units true (
        lib.optionals (!plain) (
          if explicit
          then bins
          else lib.filter tested bins
        )
        ++ lib.filter (target: enabled target && selfTested target) (ofKind "bin")
      );

      tests = units false (pick {
        kind = "test";
        flag = "tests";
        every = _: all "tests";
      });

      benches = units false (pick {
        kind = "bench";
        flag = "benches";
        every = _: all "benches";
      });

      examples = units false (lib.optionals (!examplesTested) examples);
      exampleTests = units true (lib.optionals examplesTested examples);

      doctest =
        if doctested
        then
          crate.unit {
            target = library;
            doctest = tool;
          }
        else null;
    };

  # With several packages selected, what was asked for by name has to exist
  # in at least one of them.
  checkSelection = crates: args: let
    names = map (crate: crate.package.name) crates;
    targets = kind: lib.concatMap (crate: lib.filter (target: target.kind == kind) crate.package.targets) crates;
    missing =
      lib.concatMap
      (
        flag: let
          wanted = lib.optionals (lib.isList (args.${flag.name} or false)) args.${flag.name};
        in
          map (name: "${flag.kind} target `${name}`") (
            lib.subtractLists (map (target: target.name) (targets flag.kind)) wanted
          )
      )
      [
        {
          name = "bins";
          kind = "bin";
        }
        {
          name = "tests";
          kind = "test";
        }
        {
          name = "benches";
          kind = "bench";
        }
        {
          name = "examples";
          kind = "example";
        }
      ]
      ++ lib.optional (((args.lib or false) || (args.doc or false)) && targets "lib" == []) "lib target";
  in
    lib.assertMsg (
      missing == []
    ) "cargo-nix: no ${lib.head missing} in ${lib.concatStringsSep ", " names}";

  derivationsOf = units:
    lib.concatMap (unit:
      if lib.isDerivation unit
      then [unit]
      else lib.attrValues unit) (
      lib.filter (unit: unit != null) (lib.attrValues units)
    );

  testsOf = units:
    lib.filter (unit: unit != null) [
      units.libTest
      units.doctest
    ]
    ++ lib.concatMap lib.attrValues [
      units.binTests
      units.tests
      units.benches
      units.exampleTests
    ];

  # The units of every selected package, by package name.
  unitsFor = {
    crates,
    verb,
    args,
    clippy ? null,
    clippyConfig ? null,
    check ? false,
    tool ? null,
  }:
    assert lib.length crates == 1 || checkSelection crates args;
      lib.listToAttrs (
        map (
          crate:
            lib.nameValuePair crate.package.name (unitsOf {
              inherit
                crate
                verb
                args
                clippy
                clippyConfig
                check
                tool
                ;
              lenient = lib.length crates > 1;
            })
        )
        crates
      );
}
