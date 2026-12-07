# The platforms of a toolchain, from its evaluated options: the host, and each
# named target, which the host compiles build scripts and proc-macros for.
{
  lib,
  cargo-nix,
}: config: let
  inherit (config) pkgs rustc stdCargoNix;
  forPlatform = import ./platform-toolchain.nix {inherit lib;};
  buildStdFor = import ./std.nix {inherit lib cargo-nix;};

  # std's own toolchain is given the release already read.
  release =
    if config.rustToolchain == null
    then null
    else if config.rustToolchain ? slice
    then config.rustToolchain
    else
      assert lib.assertMsg (rustc == null) "cargo-nix: the toolchain sets both `rustToolchain` and `rustc`. Keep one.";
        cargo-nix.rustToolchain {
          inherit pkgs;
          toolchain = config.rustToolchain;
        };

  # nixpkgs' rustc keeps its library source apart, and a bundle such as
  # rust-overlay's has it inside when it has the `rust-src` component.
  # nixpkgs' rustc is the one carrying `llvmPackages`, which spares
  # evaluating nixpkgs' own rustc to compare against.
  library =
    if config.rustSrc != null
    then config.rustSrc
    else if release != null
    then release.rustSrc
    else if rustc == null || rustc ? llvmPackages
    then pkgs.rustPlatform.rustLibSrc
    else "${rustc}/lib/rustlib/src/rust/library";

  # A platform that builds std carries its settings, and the sysroot of the
  # std built for a workspace's profiles.
  withStd = name: settings: platform:
    if settings == null
    then platform
    else
      assert lib.assertMsg (stdCargoNix != null)
      "cargo-nix: toolchain target `${name}` builds std, so the toolchain needs `stdCargoNix`: a checked-in Cargo.nix for rust-src, written with the workspace's generateStd, or cargo-nix.lib.generateCargoNix to generate it during evaluation.";
        platform
        // {
          buildStd = settings;
          stdSysroot = buildStdFor {
            inherit pkgs platform stdCargoNix;
            rustSrc = library;
            buildStd = settings;
          };
        };

  platformOf = {
    name,
    hostPlatform ? null,
    triple,
    platformPkgs,
    settings,
  }:
    withStd name settings.buildStd (forPlatform {
      inherit name hostPlatform triple;
      inherit (settings) linker runner rustflags rustdocflags env cfg;
      buildPkgs = pkgs;
      pkgs = platformPkgs;
      inherit release;
      # A platform that builds std, or names its own sysroot, takes no
      # prebuilt std.
      prebuiltStd = settings.buildStd == null && !(lib.elem "--sysroot" settings.rustflags);
      inherit
        (config)
        rustc
        clippy
        llvmTools
        cargoConfig
        cargoConfigIgnore
        ;
    });

  hostPlatform = platformOf {
    name = "host";
    inherit (config.host) triple;
    platformPkgs = pkgs;
    settings = config.host;
  };
in {
  host = hostPlatform;
  targets = lib.mapAttrs (name: target:
    platformOf {
      inherit name hostPlatform;
      inherit (target) triple;
      platformPkgs = target.pkgs;
      settings = target;
    })
  config.targets;
  # For the workspace's generateStd and stdCargoNixCheck.
  inherit stdCargoNix;
  rustSrc = library;
}
