# The arguments commands take, and the checks on them.
{lib}: rec {
  # The target flags of cargo's command line. A plural one takes `true` for
  # cargo's plural flag (`--bins`), or names for its singular (`--bin a`).
  targetFlags = [
    "lib"
    "bins"
    "tests"
    "benches"
    "examples"
    "allTargets"
    "doc"
  ];

  # Arguments every command takes, which are not derivation attributes.
  commonArguments =
    [
      "package"
      "src"
      "features"
      "noDefaultFeatures"
      "allFeatures"
      "profile"
      "packages"
      "workspace"
      "exclude"
    ]
    ++ targetFlags;

  # The arguments only some commands take. Another command refuses them, so
  # one given to the wrong command is never ignored.
  commandArguments = {
    build = [];
    check = [];
    checkDeterministic = [];
    bench = [];
    clippy = ["flags" "config"];
    doc = ["noDeps" "json" "flags"];
    test = ["runner" "testArgs" "coverageIgnore" "run"];
    nextest = ["config" "flags" "testArgs" "coverageIgnore" "run"];
    semverChecks = ["baseline"];
    uiTest = ["dir"];
  };

  # Cargo brings dev-dependencies in when it builds a test, a bench or an
  # example. `cargo test` and `cargo bench` always do.
  needsDev = verb: args:
    verb
    == "test"
    || verb == "bench"
    || lib.any (flag: (args.${flag} or false) != false && (args.${flag} or []) != []) [
      "tests"
      "benches"
      "examples"
      "allTargets"
    ];

  # `crates` and `resolve` take only what selects packages and features.
  selectionArguments = method: args: let
    unknown = lib.subtractLists commonArguments (lib.attrNames args);
  in
    assert lib.assertMsg (unknown == [])
    "cargo-nix: `${method}` takes no argument `${lib.head unknown}`. It takes ${lib.concatStringsSep ", " commonArguments}."; args;

  # The arguments of a command that are not its own are set on the result,
  # and only `meta` and `passthru` may be. Anything else is likely a typo, an
  # argument of another command, or a workspace setting such as `coverage`.
  derivationArguments = command: args: drv: let
    own = commonArguments ++ commandArguments.${command};
    extra = removeAttrs args own;
    unknown = lib.subtractLists [
      "meta"
      "passthru"
    ] (lib.attrNames extra);
    elsewhere = lib.attrNames (lib.filterAttrs (_: names: lib.elem (lib.head unknown) names) commandArguments);
  in
    assert lib.assertMsg (unknown == [])
    "cargo-nix: `${command}` takes no argument `${lib.head unknown}`${
      lib.optionalString (elsewhere != []) ", which is for ${lib.concatStringsSep " and " elsewhere}"
    }. It takes ${lib.concatStringsSep ", " own}, and `meta` and `passthru` for its result. Change the result's derivation with `.overrideAttrs`, and workspace settings such as `coverage` with `cargo.extend`.";
    # `meta` joins what the command set, such as `mainProgram`, so giving
    # a description does not drop it.
      drv.overrideAttrs (old:
        extra
        // lib.optionalAttrs (extra ? meta) {
          meta = (old.meta or {}) // extra.meta;
        });
}
