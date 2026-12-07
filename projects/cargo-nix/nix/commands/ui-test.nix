# `uiTest`: checks each Rust file of a directory, in a derivation of its own,
# against the `//@` headers and `//~` annotations it holds. Each is compiled
# as one of the package's tests would be, against its lib, dependencies and
# dev-dependencies, with the environment `cargo.compileEnv` gives.
{
  lib,
  resolved,
  libTarget,
  nameOf,
  derivationArguments,
  tools,
  ...
}: args: let
  compileEnv = import ../crate/compile-env.nix {inherit lib;};
  inherit (resolved args "test") crates toolchain;
  crate = lib.head crates;
  library = libTarget crate.package;
  inherit (toolchain.host) pkgs;

  dir = args.dir or (throw "cargo-nix: `uiTest` needs `dir`, the directory of the UI tests, such as `./tests/ui`.");
  entries = builtins.readDir dir;
  names = map (lib.removeSuffix ".rs") (
    lib.filter (name: entries.${name} == "regular" && lib.hasSuffix ".rs" name && !lib.hasSuffix ".expanded.rs" name) (
      lib.attrNames entries
    )
  );

  # The environment the package's doctests are compiled in, which is that of
  # a crate compiled against the package as one of its tests.
  environment = compileEnv.describe (crate.call {
    target = library;
    doctest = tools.cargo-nix-doctest;
  });
  # A proc-macro's tests are built for this machine, as under cargo.
  runner = lib.optionalString (!crate.isProcMacro && toolchain.runner != null) (toString toolchain.runner);
  attributes = {
    nativeBuildInputs = [
      environment.rustc
      tools.cargo-nix-ui-test
    ];
    inherit (environment) env;
  };

  # Each file is a store path of its own, so editing one test reruns only
  # that test.
  testOf = name: let
    file = dir + "/${name}.rs";
    snapshot = "${name}.expanded.rs";
    expands = lib.any (line: builtins.match "[[:space:]]*//@[[:space:]]*expand[[:space:]]*" line != null) (
      lib.splitString "\n" (builtins.readFile file)
    );
    # rustc names the file in diagnostics as it is given it.
    prepare = ''
      ${environment.setup}
      cp ${file} ${lib.escapeShellArg "${name}.rs"}
    '';
    arguments = ''--file ${lib.escapeShellArg "${name}.rs"} --edition ${crate.package.edition} -- "''${rustcArgs[@]}"'';
    expansion = pkgs.runCommand "${name}.expanded.rs" attributes ''
      ${prepare}
      cargo-nix-ui-test expand ${arguments} > $out
    '';
  in
    pkgs.runCommand "${name}-ui" (attributes
      // {
        passthru = lib.optionalAttrs expands {inherit expansion;};
      }) ''
      ${prepare}
      cargo-nix-ui-test check \
        ${lib.optionalString expands "--expanded ${expansion}"} \
        ${lib.optionalString (entries ? ${snapshot}) "--snapshot ${dir + "/${snapshot}"}"} \
        --runner ${lib.escapeShellArg runner} \
        ${arguments}
      touch $out
    '';

  tests = lib.genAttrs names testOf;
  expanding = lib.filterAttrs (_: test: test ? expansion) tests;
  bless = pkgs.writeShellApplication {
    name = "${crate.package.name}-ui-bless";
    text =
      if expanding == {}
      then ''echo "No UI test has \`//@ expand\`." >&2''
      else
        lib.concatStrings (lib.mapAttrsToList (name: test: ''
            cp --no-preserve=mode ${test.expansion} ${lib.escapeShellArg "${name}.expanded.rs"}
          '')
          expanding);
  };
in
  assert lib.assertMsg (lib.length crates == 1) "cargo-nix: `uiTest` checks one package, named with `package` or `src`.";
  assert lib.assertMsg (library != null) "cargo-nix: `uiTest` compiles against `${crate.package.name}`'s lib, and it has none.";
  assert lib.assertMsg (lib.isPath dir) "cargo-nix: `uiTest`'s `dir` is a path, such as `./tests/ui`.";
    derivationArguments "uiTest" args (pkgs.runCommand "${nameOf crates args}-ui" {
        tests = lib.attrValues tests;
        passthru = {inherit tests bless;};
      } ''
        touch $out
      '')
