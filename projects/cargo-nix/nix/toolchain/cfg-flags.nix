# What rustflags change in a triple's cfg set, as cargo applies them when it
# matches platform-specific dependencies.
{lib}: rec {
  # The `--cfg` and `-C` arguments among rustflags, which cargo passes to
  # `rustc --print cfg` too.
  cfgArguments = flags: let
    flag = lib.head flags;
    rest = lib.tail flags;
    next = lib.head rest;
  in
    if flags == []
    then []
    else if flag == "--cfg" && rest != []
    then [{cfg = next;}] ++ cfgArguments (lib.tail rest)
    else if lib.hasPrefix "--cfg=" flag
    then [{cfg = lib.removePrefix "--cfg=" flag;}] ++ cfgArguments rest
    else if (flag == "-C" || flag == "--codegen") && rest != []
    then [{codegen = next;}] ++ cfgArguments (lib.tail rest)
    else if lib.hasPrefix "--codegen=" flag
    then [{codegen = lib.removePrefix "--codegen=" flag;}] ++ cfgArguments rest
    else if lib.hasPrefix "-C" flag
    then [{codegen = lib.removePrefix "-C" flag;}] ++ cfgArguments rest
    else cfgArguments rest;

  # A cfg set as cargo sees it with these rustflags: `--cfg` adds a name or a
  # value, and `-C target-feature` adds and removes features.
  # shortcut: features a feature implies, such as `avx` for `+avx2`, are not
  # added, and a feature the target does not have, such as `+avx2` on aarch64,
  # is added although rustc ignores it. Set the platform's `cfg` where a
  # dependency table depends on either.
  withFlags = cfg: flags: let
    arguments = cfgArguments flags;
    cfgs = map (argument: argument.cfg) (lib.filter (argument: argument ? cfg) arguments);
    pairs = map (text: builtins.match "([^=]+)=\"(.*)\"" text) cfgs;
    names = lib.filter (text: !(lib.hasInfix "=" text)) cfgs;
    added =
      lib.foldl' (
        values: pair: let
          key = lib.elemAt pair 0;
        in
          values // {${key} = (values.${key} or []) ++ [(lib.elemAt pair 1)];}
      )
      cfg.values (lib.filter (pair: pair != null) pairs);
    changes =
      lib.concatMap (
        argument:
          lib.optionals (argument ? codegen && lib.hasPrefix "target-feature=" argument.codegen) (
            lib.splitString "," (lib.removePrefix "target-feature=" argument.codegen)
          )
      )
      arguments;
    # In order, as rustc applies them, so a later change wins.
    features =
      lib.foldl' (
        features: change:
          if lib.hasPrefix "+" change
          then lib.unique (features ++ [(lib.removePrefix "+" change)])
          else if lib.hasPrefix "-" change
          then lib.remove (lib.removePrefix "-" change) features
          else features
      ) (added.target_feature or [])
      changes;
  in
    cfg
    // {
      names = lib.unique (cfg.names ++ names);
      values =
        added
        // {
          target_feature = features;
        };
    };

  # True when the rustflags name a CPU, whose features only rustc knows.
  namesCpu = flags: lib.any (argument: argument ? codegen && lib.hasPrefix "target-cpu=" argument.codegen) (cfgArguments flags);
}
