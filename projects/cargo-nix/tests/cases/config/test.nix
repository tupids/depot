# Configuration files: the toolchain's `.cargo/config.toml`, and a clippy
# configuration given to the clippy command.
{
  pkgs,
  cargo-nix,
  source,
  workspace,
  prints,
  fails,
  platformsOf,
  ...
}: let
  configured = settings:
    cargo-nix.fromCargoLock {
      src = source;
      cargoNix = source + "/Cargo.nix";
      toolchain = {inherit pkgs;} // settings;
    };
  withCargoConfig = configured {cargoConfig = ./.cargo/config.toml;};
  cfgTables = platformsOf {
    inherit pkgs;
    cargoConfig = ./cfg-tables.toml;
  };
  ignoreEverything = [
    "build.target"
    "target.*.linker"
    "target.*.runner"
    "profile"
    "env.DATA"
  ];
in {
  facts = {
    "a cfg table applies when its expression holds" = builtins.elem "unix_only" cfgTables.host.rustflags;
    "a cfg table is left out when its expression does not hold" = !(builtins.elem "windows_only" cfgTables.host.rustflags);
    "build rustflags give way to a target table that applies" = !(builtins.elem "from_build" cfgTables.host.rustflags);

    "a relative environment variable is left out" =
      !(
        (platformsOf {
          inherit pkgs;
          cargoConfig = ./relative-env.toml;
          cargoConfigIgnore = ["env.DATA"];
        }).host.env ? DATA
      );

    "a setting cargo-nix cannot follow is refused" =
      fails
      (
        platformsOf {
          inherit pkgs;
          cargoConfig = ./ignored.toml;
        }
      ).host.env;

    "a setting cargo-nix does not read is refused" =
      fails
      (platformsOf {
        inherit pkgs;
        cargoConfig = ./source.toml;
      }).host.triple;

    "an ignored key path covers the setting and everything below it" =
      (platformsOf {
        inherit pkgs;
        cargoConfig = ./source.toml;
        cargoConfigIgnore = ["source"];
      }).host.triple
      == "x86_64-unknown-linux-gnu";

    "an ignored path that matches nothing is refused" =
      fails
      (platformsOf {
        inherit pkgs;
        cargoConfig = ./source.toml;
        cargoConfigIgnore = ["source" "alias"];
      }).host.triple;

    "an ignored relative environment variable is left out" = let
      toolchain = platformsOf {
        inherit pkgs;
        cargoConfig = ./ignored.toml;
        cargoConfigIgnore = ignoreEverything;
      };
    in
      toolchain.host.env == {GREETING = "hello";};

    "an ignored section is left out even where cargo-nix reads it" = let
      toolchain = platformsOf {
        inherit pkgs;
        cargoConfig = ./ignored.toml;
        cargoConfigIgnore = ignoreEverything ++ ["build"];
      };
    in
      !(builtins.elem "from_config" toolchain.host.rustflags);

    # A triple with a dot in it is one key, written with `\.`.
    "an escaped dot matches a key that holds one" = let
      dotted = builtins.toFile "dotted.toml" ''
        [target."wasm32-wasip0.2"]
        linker = "/usr/bin/cc"
      '';
      ignoring = ignore:
        (platformsOf {
          inherit pkgs;
          cargoConfig = dotted;
          cargoConfigIgnore = [ignore];
        }).host.triple;
    in
      ignoring "target.wasm32-wasip0\\.2"
      == pkgs.stdenv.hostPlatform.rust.rustcTarget
      && fails (ignoring "target.wasm32-wasip0.2");

    "an ignored setting cargo-nix reads is left out" = let
      toolchain = platformsOf {
        inherit pkgs;
        cargoConfig = ./ignored.toml;
        cargoConfigIgnore = ignoreEverything ++ ["env.GREETING"];
      };
    in
      toolchain.host.env == {} && builtins.elem "from_config" toolchain.host.rustflags;
  };

  checks = {
    # Without the configuration, `GREETING` is unset and the crate does not
    # compile, so only the configured build is checked.
    runs = prints "${withCargoConfig.build {package = "app";}}/bin/app" "true hello 6";
    tests = withCargoConfig.test {package = "app";};
    nextest = withCargoConfig.nextest {package = "app";};

    # The given configuration allows two arguments, and `sum` takes three.
    # It is not named clippy.toml, which clippy would find on its own.
    clippy-config =
      pkgs.testers.testBuildFailure
      (withCargoConfig.clippy {
        package = "app";
        config = ./strict-clippy.toml;
      }).lib;
    clippy-without-config = withCargoConfig.clippy {package = "app";};

    # A configuration ignoring every setting cargo-nix cannot follow still
    # builds with the ones it can.
    ignored = prints "${
      (configured {
        cargoConfig = ./ignored.toml;
        cargoConfigIgnore = ignoreEverything;
      }).build
      {package = "app";}
    }/bin/app" "true hello 6";
  };
}
