# Each target is compiled from its own files only: the directory holding its
# entry point, which the lib owns when entry points share one, and files no
# target owns. A binary links the library instead of seeing its sources.
{
  pkgs,
  lib,
  source,
  workspace,
  prints,
  fails,
  ...
}: let
  built = workspace.build {
    package = "app";
    bins = true;
    tests = true;
  };
  library = (workspace.crates {package = "app";}).lib;
  sourceOf = unit: unit.env.CARGO_MANIFEST_DIR;
  crateOf = module: (workspace.extend {crates.app = module;}).crates {package = "app";};
  buildOf = module:
    (workspace.extend {crates.app = module;}).build {
      package = "app";
      bins = true;
    };
  testsOf = module: (workspace.extend {crates.app = module;}).test {package = "app";};
  has = unit: file: builtins.pathExists "${sourceOf unit}/${file}";
in {
  facts = {
    "the library sees its directory, not the binaries'" =
      has library "src/lib.rs"
      && has library "src/store.rs"
      && !has library "src/main.rs"
      && !has library "src/bin"
      && !has library "build.rs"
      && !has library "tests";
    "the default binary sees only its entry point in the library's directory" =
      has built.bins.app "src/main.rs" && !has built.bins.app "src/store.rs" && !has built.bins.app "src/lib.rs";
    "a binary in its own directory sees that directory" =
      has built.bins.tool "src/bin/tool/helper.rs" && !has built.bins.tool "src/bin/small.rs" && !has built.bins.tool "src/main.rs";
    "a single-file binary sees only itself" = has built.bins.small "src/bin/small.rs" && !has built.bins.small "src/bin/tool";
    "a test sees the tests' shared directory, not another test" =
      has built.tests.first "tests/common/mod.rs" && !has built.tests.first "tests/second.rs" && !has built.tests.first "src/lib.rs";
    "the build script sees only build.rs" = let
      script = (workspace.crates {package = "app";}).buildScript;
    in
      has script "build.rs" && !has script "src/lib.rs";
    "every target sees Cargo.toml" = has built.bins.small "Cargo.toml";

    "a target's src adds files to its region alone" = let
      crate = crateOf {buildScript.src = source + "/proto";};
    in
      has crate.buildScript "proto/schema.txt" && !has crate.lib "proto/schema.txt";
    "files added to a binary leave the library's derivation alone" =
      (crateOf {bin.tool.src = source + "/proto";}).lib.drvPath == library.drvPath;
    "mkForce replaces a region" = let
      small =
        (buildOf ({lib, ...}: {
          bin.small.src = lib.mkForce (lib.fileset.unions [
            (source + "/Cargo.toml")
            (source + "/src/bin/small.rs")
          ]);
        })).bins.small;
    in
      has small "src/bin/small.rs" && !has small "Cargo.lock";
    "a target reads another target's src" =
      has (buildOf ({config, ...}: {bin.tool.src = config.lib.src;})).bins.tool "src/store.rs";
    "a target the package does not have is refused" = fails (buildOf {bin.nope.env.X = "1";});
    "default reaches every target" = let
      marked = buildOf {default.env.MARK = "yes";};
    in
      marked.bins.tool.env.MARK == "yes" && (crateOf {default.env.MARK = "yes";}).lib.env.MARK == "yes";
    "a target's own settings stay on it" = let
      marked = buildOf {bin.tool.env.MARK = "yes";};
    in
      marked.bins.tool.env.MARK == "yes" && !(marked.bins.small.env ? MARK);
    "lib.test reaches only the library's unit tests" = let
      ran = testsOf {lib.test.env.MARK = "yes";};
    in
      ran.libTest.executable.env.MARK == "yes" && !(ran.doctest.executable.env ? MARK) && !(ran.binTests.app.executable.env ? MARK);
    "lib.doctest reaches only the doctests" = let
      ran = testsOf {lib.doctest.env.MARK = "yes";};
    in
      ran.doctest.executable.env.MARK == "yes" && !(ran.libTest.executable.env ? MARK);
    "bin.<name>.test reaches only that binary's tests" = let
      ran = testsOf {bin.app.test.env.MARK = "yes";};
    in
      ran.binTests.app.executable.env.MARK == "yes" && !(ran.binTests.tool.executable.env ? MARK);
    "a target's rustflags append to default's" =
      lib.elem "from_bin"
      (buildOf {
        default.rustflags = ["--cfg" "from_default"];
        bin.tool.rustflags = ["--cfg" "from_bin"];
      }).bins.tool.rustcArgs
      && lib.elem "from_default"
      (buildOf {
        default.rustflags = ["--cfg" "from_default"];
        bin.tool.rustflags = ["--cfg" "from_bin"];
      }).bins.tool.rustcArgs;
  };

  checks = {
    runs = prints "${built}/bin/app" "library yes";
    tool = prints "${built}/bin/tool" "tool";
    tests = workspace.test {package = "app";};
    # rustc refuses to link a library built to abort into a binary that
    # unwinds, as https://doc.rust-lang.org/reference/linkage.html#prohibited-linkage-and-unwinding requires.
    mixed-panic = pkgs.testers.testBuildFailure (buildOf {lib.profile.panic = "abort";}).bins.app;
  };
}
