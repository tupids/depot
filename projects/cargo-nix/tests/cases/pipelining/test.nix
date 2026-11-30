# With pipelining, only what is linked waits for a dependency's code.
# Everything else starts from its metadata.
{
  lib,
  workspace,
  prints,
  fails,
  ...
}: let
  externOf = unit: lib.findFirst (argument: lib.hasPrefix "dep=" argument) null unit.rustcArgs;
  unpipelined = workspace.extend {pipelining = false;};
in {
  facts = {
    "a library reads its dependency's metadata" = lib.hasSuffix ".rmeta" (externOf (workspace.crates {package = "app";}).lib);
    "clippy reads its dependency's metadata" = lib.hasSuffix ".rmeta" (externOf (workspace.clippy {package = "app";}).lib);
    "a linked binary reads its dependency's code" = lib.hasSuffix ".rlib" (externOf (workspace.build {package = "app";}).bins.app);
    "without pipelining a library reads its dependency's code" =
      lib.hasSuffix ".rlib" (externOf (unpipelined.crates {package = "app";}).lib);

    # The commands were made with the original settings.
    "setting the attribute with // changes nothing" =
      lib.hasSuffix ".rmeta" (externOf ((workspace // {pipelining = false;}).crates {package = "app";}).lib);
    "a crate change applies beside a setting in the same module" = let
      tagged = workspace.extend {
        crates.dep.default.rustflags = ["--cfg" "tagged"];
        pipelining = false;
      };
    in
      lib.elem "tagged" ((tagged.crates {package = "app";}).transitive."dep-0.1.0".lib.rustcArgs);
    "extend refuses an unknown option" = fails (workspace.extend {nope = true;}).config.profile;
  };

  checks = {
    unpipelined = prints "${unpipelined.build {package = "app";}}/bin/app" "app uses dep";
    unpipelined-tests = unpipelined.test {workspace = true;};
    # Each library's metadata compiles the same way twice.
    deterministic = workspace.checkDeterministic {workspace = true;};
  };
}
