# Rustflags that change cfg values, and so the dependencies cargo picks:
# `--cfg` names and values, and `-C target-feature` in the order given, in its
# short and long forms.
{...}: let
  app = rustflags: {
    arguments.packages = ["app"];
    inherit rustflags;
  };
in {
  oracle = [
    (app [])
    (app ["--cfg" "fast_path"])
    (app ["--cfg" ''level="high"''])
    (app ["-C" "target-feature=+avx2"])
    (app ["-Ctarget-feature=+avx2,-avx2"])
    (app ["--codegen" "target-feature=+avx2"])
  ];
}
