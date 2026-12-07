# Changing crates through the crates module: by name, by name and version,
# per unit, and how definitions merge. Where tests run is set by the call.
{
  pkgs,
  lib,
  workspace,
  prints,
  fails,
  ...
}: let
  runs = changed: "${changed.build {package = "app";}}/bin/app";
  built = workspace.build {package = "app";};
  same = a: b: a.drvPath == b.drvPath;
  dep = changed: arguments: (changed.crates ({package = "app";} // arguments)).transitive."dep-0.1.0";
  flagsOf = changed: (dep changed {}).lib.rustcArgs;
  hasFlags = flags: unit: lib.hasInfix (lib.concatStringsSep " " flags) (lib.concatStringsSep " " unit.rustcArgs);

  # Without dep's default feature, it reports itself quiet.
  quiet = {lib, ...}: {manifest.features.default = lib.mkForce [];};

  # What the crates module is told about each crate.
  seen = workspace.extend {crates = {category, ...}: {dep.default.env.SEEN = category;};};
  categoryOf = arguments: (dep seen arguments).lib.env.SEEN;

  # A variable on every unit of app, and one only on its binary's test units.
  marked = workspace.extend {
    crates.app = {
      default.env.MARK = "every";
      bin.app.test.env.TESTS_ONLY = "yes";
    };
  };

  # Definitions from fromCargoLock's module and two extends merge.
  layered =
    (workspace.extend {crates.dep.default.rustflags = ["--cfg" "one"];}).extend {crates.dep.default.rustflags = ["--cfg" "two"];};
  forced = layered.extend ({lib, ...}: {crates.dep.default.rustflags = lib.mkForce ["--cfg" "only"];});

  # Another crate's settings, as built.
  alternative = ./alternative;
  referring = workspace.extend {
    crates = {crates, ...}: {
      dep.src = alternative;
      app.default.env.DEP_SRC = "${crates."dep-0.1.0".src}";
    };
  };
in {
  facts = {
    "a key naming no package is refused" = fails ((workspace.extend {crates.dpe.default.rustflags = [];}).build {package = "app";});
    "an unknown crate option is refused" = fails ((workspace.extend {crates.dep.default.rustflag = [];}).build {package = "app";});
    "a mistyped crate option is refused" = fails ((workspace.extend {crates.dep.default.rustflags = "x";}).build {package = "app";});
    "resolve refuses an argument it does not take" = fails (workspace.resolve {packge = "app";});
    "a command refuses another command's argument" = fails (workspace.build {
      package = "app";
      runner = workspace.runners.default {};
    });
    "a setting is not a command argument" = fails (workspace.build {
      package = "app";
      coverage = true;
    });

    "the crates module is told a build's crate is regular" = categoryOf {} == "regular";
    "the crates module is told a test's crate is dev" = categoryOf {tests = true;} == "dev";

    "env reaches a crate's bins" = (marked.build {package = "app";}).bins.app.env.MARK == "every";
    "env reaches a crate's tests" =
      (marked.build {
        package = "app";
        tests = true;
      }).binTests.app.env.MARK
      == "every";
    "a unit's env reaches only that unit" =
      !((marked.build {package = "app";}).bins.app.env ? TESTS_ONLY)
      && (marked.build {
        package = "app";
        tests = true;
      }).binTests.app.env.TESTS_ONLY
      == "yes";
    "a crate's env reaches both pipelined steps" = let
      tagged = dep (workspace.extend {crates.dep.default.env.STEP = "both";}) {};
    in
      tagged.lib.env.STEP == "both" && tagged.metadataOnly.env.STEP == "both";

    "lists from several modules append" = hasFlags ["--cfg" "one"] (dep layered {}).lib && hasFlags ["--cfg" "two"] (dep layered {}).lib;
    "a crate's own list items come first" = let
      added = workspace.extend {crates.app.default.deps = [{inherit (lib.head (workspace.crates {package = "app";}).deps) name crate;}];};
    in
      (lib.head (added.crates {package = "app";}).deps).name == "dep";
    "mkForce replaces them" = hasFlags ["--cfg" "only"] (dep forced {}).lib && !lib.elem "one" (flagsOf forced);
    "mkIf applies a definition only where it holds" = let
      conditional = workspace.extend {
        crates = {
          target,
          lib,
          ...
        }: {dep = lib.mkIf (target == "nowhere") {default.rustflags = ["--cfg" "never"];};};
      };
    in
      !lib.elem "never" (flagsOf conditional);
    "one profile setting keeps the others" = let
      tuned = dep (workspace.extend {crates.dep.default.profile.opt-level = 1;}) {};
      original = dep workspace {};
    in
      tuned.settings.profile.opt-level == 1 && removeAttrs tuned.settings.profile ["opt-level"] == removeAttrs original.settings.profile ["opt-level"];
    "a plain src replaces the crate's own" = (dep (workspace.extend {crates.dep.src = alternative;}) {}).src == alternative;
    "two different plain srcs are refused" =
      fails
      (dep (workspace.extend {
        crates.dep.src = alternative;
        imports = [{crates.dep.src = ./crates/dep;}];
      }) {}).src;

    "a crate reads another crate's settings as built" =
      (referring.build {package = "app";}).bins.app.env.DEP_SRC == "${alternative}";
    "base removes one dependency" = let
      without = workspace.extend {
        crates.app = {
          base,
          lib,
          ...
        }: {default.deps = lib.mkForce (lib.filter (extern: extern.name != "dep") base.deps);};
      };
    in
      (without.crates {package = "app";}).deps == [];

    "a test call's run inputs reach where its tests run" =
      lib.elem pkgs.hello
      (workspace.test {
        package = "app";
        run.nativeBuildInputs = [pkgs.hello];
      }).binTests.app.nativeBuildInputs;
    "a test call's run env stays off the compile" =
      !((workspace.test {
        package = "app";
        run.env.RUN_GREETING = "hello";
      }).binTests.app.executable.env
      ? RUN_GREETING);
    "a test call's run takes what buildScript.run takes" = fails (workspace.test {
      package = "app";
      run.packages = [];
    });
    "bin.<name>.test reaches clippy of that binary's tests" =
      (marked.clippy {
        package = "app";
        allTargets = true;
      }).binTests.app.env.TESTS_ONLY
      == "yes"
      && !((marked.clippy {package = "app";}).bins.app.env ? TESTS_ONLY);

    "a result's override changes an argument" = same (built.override {profile = "dev";}) (workspace.build {
      package = "app";
      profile = "dev";
    });
    "a result's overrides chain" = same ((built.override {profile = "dev";}).override {tests = true;}) (
      workspace.build {
        package = "app";
        profile = "dev";
        tests = true;
      }
    );
  };

  checks = {
    unchanged = prints (runs workspace) "LOUD untagged";
    by-name = prints (runs (workspace.extend {crates.dep = quiet;})) "quiet untagged";
    by-version = prints (runs (workspace.extend {crates."dep-0.1.0" = quiet;})) "quiet untagged";
    env = prints (runs (workspace.extend {crates.dep.default.env.DEP_TAG = "from-env";})) "LOUD from-env";
    attrs = prints (runs (
      workspace.extend {
        crates.dep.default.overrideAttrs = previous: {env = previous.env // {DEP_TAG = "from-attrs";};};
      }
    )) "LOUD from-attrs";
    src = prints (runs (workspace.extend {crates.dep.src = alternative;})) "alternative from-src";

    # The call's env reaches where app's own test runs, and without it the
    # test fails.
    run-env = workspace.test {
      package = "app";
      run.env.RUN_GREETING = "hello";
    };
    run-env-nextest = workspace.nextest {
      package = "app";
      run.env.RUN_GREETING = "hello";
    };
    needs-run-env = pkgs.testers.testBuildFailure (workspace.test {package = "app";}).binTests.app;
  };
}
