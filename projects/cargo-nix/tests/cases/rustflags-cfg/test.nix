# Rustflags that change cfg values, and so the dependencies cargo picks:
# `--cfg` names and values, and `-C target-feature` in the order given, in its
# short and long forms.
{
  lib,
  onArm,
  ...
}: let
  app = rustflags: {
    arguments.packages = ["app"];
    inherit rustflags;
  };
in {
  oracle =
    [
      (app [])
      (app ["--cfg" "fast_path"])
      (app ["--cfg" ''level="high"''])
      (app ["-Ctarget-feature=+avx2,-avx2"])
    ]
    # avx2 is an x86 feature. rustc leaves it out of an arm target's cfg, where cargo-nix adds
    # whatever feature the flags name (nix/toolchain/cfg-flags.nix).
    ++ lib.optionals (!onArm) [
      (app ["-C" "target-feature=+avx2"])
      (app ["--codegen" "target-feature=+avx2"])
    ];
}
