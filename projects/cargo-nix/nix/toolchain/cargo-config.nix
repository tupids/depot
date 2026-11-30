# What a toolchain takes from a `.cargo/config.toml`. Every other setting is
# refused, so one that would change a cargo build is never ignored in silence,
# until `cargoConfigIgnore` names its key path. An ignored setting is left out
# whether or not cargo-nix would read it.
{lib}: {
  cargoConfig,
  cargoConfigIgnore,
  triple,
}: let
  config =
    if cargoConfig == null
    then {}
    else lib.importTOML cargoConfig;
  cfgExpression = import ./cfg-expression.nix {inherit lib;};

  isRelative = value: lib.isAttrs value && (value.relative or false);

  # Every setting as its key path, a list of keys down to a value that is not
  # a table.
  leaves = prefix: value:
    if lib.isAttrs value
    then lib.concatLists (lib.mapAttrsToList (key: leaves (prefix ++ [key])) value)
    else [prefix];
  paths = leaves [] config;

  # The settings read below. A relative `[env]` value points into the source
  # tree, which a build cannot see, so it is not read.
  isRead = path: let
    at = lib.elemAt path;
    length = lib.length path;
  in
    (length == 2 && at 0 == "build" && lib.elem (at 1) ["rustflags" "rustdocflags"])
    || (length == 3 && at 0 == "target" && at 2 == "rustflags")
    || (at 0 == "env" && length >= 2 && !(isRelative config.env.${at 1}));

  # A pattern's keys, split on `.`. `\.`, `\*` and `\\` are a literal dot,
  # star and backslash, for keys that hold them. A key that is a lone `*`
  # matches any one key.
  parsePattern = pattern: let
    step = state: character:
      if state.escaped
      then
        if lib.elem character ["." "*" "\\"]
        then
          state
          // {
            escaped = false;
            key = state.key + character;
            any = false;
          }
        else throw "cargo-nix: cargoConfigIgnore has `${pattern}`, where `\\${character}` is no escape. Only `\\.`, `\\*` and `\\\\` are."
      else if character == "\\"
      then state // {escaped = true;}
      else if character == "."
      then
        state
        // {
          keys = state.keys ++ [{inherit (state) key any;}];
          key = "";
          any = false;
        }
      else if character == "*" && state.key == "" && !state.any
      then
        state
        // {
          key = "*";
          any = true;
        }
      else
        state
        // {
          key = state.key + character;
          any = false;
        };
    end = lib.foldl' step {
      keys = [];
      key = "";
      any = false;
      escaped = false;
    } (lib.stringToCharacters pattern);
  in
    if end.escaped
    then throw "cargo-nix: cargoConfigIgnore has `${pattern}`, which ends in a lone `\\`."
    else end.keys ++ [{inherit (end) key any;}];

  # A key as a pattern matches it, with the characters patterns use escaped.
  escapeKey = lib.replaceStrings ["\\" "." "*"] ["\\\\" "\\." "\\*"];

  # An ignored path covers everything below it.
  matches = pattern: path: let
    keys = parsePattern pattern;
  in
    lib.length keys
    <= lib.length path
    && lib.all (pair: pair.fst.any || pair.fst.key == pair.snd) (lib.zipLists keys path);
  isIgnored = path: lib.any (pattern: matches pattern path) cargoConfigIgnore;

  unread = lib.filter (path: !isRead path && !isIgnored path) paths;

  # The configuration without its ignored settings, which is all that is
  # read below.
  prune = prefix: value:
    if lib.isAttrs value
    then
      lib.mapAttrs (key: prune (prefix ++ [key])) (
        lib.filterAttrs (key: _: !isIgnored (prefix ++ [key])) value
      )
    else value;
  kept = prune [] config;
  unusedIgnores = lib.filter (pattern: !lib.any (matches pattern) paths) cargoConfigIgnore;

  # The reason the refusal gives for a setting cargo-nix does not read, with
  # what to do instead for the ones people commonly set.
  reason = path: let
    at = lib.elemAt path;
  in
    if at 0 == "target" && lib.length path == 3 && lib.elem (at 2) ["linker" "runner"]
    then "`${at 2}` names a program outside Nix. Give the toolchain's target a `${at 2}` instead."
    else if path == ["build" "target"]
    then "targets are chosen with `cargo.toolchain.<name>`, from the toolchain's `targets`."
    else if at 0 == "profile"
    then "profiles come from the workspace's Cargo.toml."
    else if at 0 == "env"
    then "a relative `[env]` path points into the source tree, which a build cannot see. Set the variable with `crates.<name>.default.env` for the crate that needs it, along with the files it names."
    else "cargo-nix does not read it.";

  # Cargo takes a list, or one string split on spaces.
  flagList = value:
    if lib.isList value
    then value
    else lib.filter (flag: flag != "") (lib.splitString " " value);
in {
  # As with cargo, the rustflags of every target table that applies, by
  # triple or by a cfg expression that holds, and `[build] rustflags` only
  # when none has any.
  rustflags = cfg: let
    applies = key: key == triple || (lib.hasPrefix "cfg(" key && cfgExpression.matches key cfg);
    fromTables = lib.concatMap (table: flagList (table.rustflags or [])) (
      lib.attrValues (lib.filterAttrs (key: _: applies key) (kept.target or {}))
    );
  in
    if fromTables != []
    then fromTables
    else flagList (kept.build.rustflags or []);

  rustdocflags = flagList (kept.build.rustdocflags or []);

  # A variable is a string, or a table with its value. A relative one is
  # refused unless ignored, and then it is gone.
  env = lib.mapAttrs (_: value:
    if lib.isString value
    then value
    else value.value) (
    lib.filterAttrs (_: value: lib.isString value || value ? value && !isRelative value) (kept.env or {})
  );

  checkIgnores = value: let
    path = lib.head unread;
    shown = lib.concatMapStringsSep "." escapeKey path;
  in
    assert lib.assertMsg (unusedIgnores == [])
    "cargo-nix: cargoConfigIgnore has `${lib.head unusedIgnores}`, which matches no setting in cargoConfig.";
    assert lib.assertMsg (unread == [])
    "cargo-nix: cargoConfig sets `${shown}`, which cargo-nix cannot follow: ${reason path} Add \"${shown}\", or a key above it, to `cargoConfigIgnore` to leave it out."; value;
}
