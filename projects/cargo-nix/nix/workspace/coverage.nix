# Coverage instruments the members compiled for the target. Proc-macros and
# host-side crates are left out, because they would write profiles while the
# build runs. Dependencies stay uninstrumented, so they are shared with other
# builds. As with cargo-llvm-cov, code sees `cfg(coverage)` and
# `cfg(coverage_nightly)`. The latter is for the unstable `#[coverage(off)]`,
# so RUSTC_BOOTSTRAP lets a stable compiler accept it.
{
  lib,
  data,
}: let
  inherit (import ./features.nix {inherit lib;}) isProcMacro;
  instrumented = lib.genAttrs (lib.filter (key: !isProcMacro data.packages.${key}) (lib.attrValues data.members)) (_: null);
  instrument = [
    "-C"
    "instrument-coverage"
    "--cfg"
    "coverage"
    "--cfg"
    "coverage_nightly"
    "--check-cfg"
    "cfg(coverage,coverage_nightly)"
  ];
in
  _final: previous:
    lib.mapAttrs
    (
      _: crate:
        crate.override (old: {
          rustflags = (old.rustflags or []) ++ instrument;
          # A target's own flags replace the crate's, so they are instrumented too.
          targets =
            lib.mapAttrs (
              _: settings:
                settings // lib.optionalAttrs (settings ? rustflags) {rustflags = settings.rustflags ++ instrument;}
            )
            (old.targets or {});
          unitOverrides =
            (old.unitOverrides or [])
            ++ [
              (previous: {
                env =
                  previous.env
                  // {
                    RUSTC_BOOTSTRAP = "1";
                  };
              })
            ];
        })
    )
    (lib.optionalAttrs (previous.category != "host") (builtins.intersectAttrs instrumented previous))
