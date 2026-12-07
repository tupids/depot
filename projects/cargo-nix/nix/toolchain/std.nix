# Builds the standard library for one platform, as cargo's `-Zbuild-std` does,
# and gathers it into a sysroot rustc can be pointed at. std's source in
# rust-src is an ordinary cargo workspace, so it is built as one.
{
  lib,
  cargo-nix,
}: {
  # The build machine's package set.
  pkgs,
  # The platform std is built for, which gives the compiler.
  platform,
  # rust-src's `library` directory, and its Cargo.nix, or a function such as
  # generateCargoNix that makes it.
  rustSrc,
  stdCargoNix,
  # `{ crates; features; }`, as cargo's `-Zbuild-std` and
  # `-Zbuild-std-features` take them.
  buildStd,
}: let
  workspace = import ../workspace {inherit lib cargo-nix;};

  # One target with the platform's triple, so build scripts keep the normal
  # std. Its crates see only the std being built, through an empty sysroot,
  # and std's unstable items are allowed, as rustc's own bootstrap does.
  toolchain = import ./eval.nix {inherit lib cargo-nix;} ({
      inherit pkgs;
      # The host compiles std's build scripts, which use unstable features too.
      host.env.RUSTC_BOOTSTRAP = "1";
      targets.std = {
        inherit (platform) triple;
        cfg = platform.printedCfg;
        env.RUSTC_BOOTSTRAP = "1";
        pkgs = platform.targetPkgs;
        inherit (platform) linker;
        rustflags = [
          "-Zforce-unstable-if-unmarked"
          "--sysroot"
          "${pkgs.emptyDirectory}"
        ];
      };
    }
    // (
      if platform.release != null
      then {rustToolchain = platform.release;}
      else {inherit (platform) rustc;}
    ));

  file =
    if lib.isFunction stdCargoNix
    then
      stdCargoNix {
        inherit toolchain;
        src = rustSrc;
      }
    else stdCargoNix;

  data = import file {
    cargo-nix.mkWorkspace = lib.id;
    root = rustSrc;
  };

  # Cargo builds std as an rlib alone, so no linker is needed for it.
  rlibOnly = package:
    package
    // {
      targets =
        map (
          target:
            if target.kind == "lib"
            then target // {crate_types = ["rlib"];}
            else target
        )
        package.targets;
    };

  libraryPackages = lib.mapAttrs (_: package:
    if package.name == "std"
    then rlibOnly package
    else package)
  data.packages;

  # Members read files beside their directories, such as core's
  # ../../stdarch, so each is compiled from its directory in rust-src,
  # which is one store path already.
  memberSources = lib.listToAttrs (map (key:
    lib.nameValuePair key {
      src = "${rustSrc}/${data.packages.${key}.source.path}";
    }) (lib.attrValues data.members));

  # Asking for `std` builds the library's `sysroot` package, which pulls in
  # std, panic_unwind, panic_abort and the rest, as cargo does.
  packages =
    if lib.elem "std" buildStd.crates
    then ["sysroot"]
    else buildStd.crates;
in
  {
    # std is built with the workspace's profiles and the name of the one in use, as cargo does.
    profiles,
    profile,
  }: let
    std =
      (workspace {
        data =
          data
          // {
            inherit profiles;
            packages = libraryPackages;
          };
        generation = {
          src = rustSrc;
          cargoNix = file;
        };
        inherit toolchain profile;
        crates = memberSources;
        remapMemberPaths = true;
        pipelining = true;
        coverage = false;
      }).toolchain.std;

    roots = lib.toList (std.crates {
      inherit packages;
      inherit (buildStd) features;
    });
    crates = lib.unique (roots ++ lib.concatMap (root: lib.attrValues root.transitive) roots);
  in
    pkgs.runCommand "sysroot-${platform.triple}" {} ''
      mkdir -p $out/lib/rustlib/${platform.triple}/lib
      for crate in ${lib.concatMapStringsSep " " (crate: "${crate.lib}") crates}; do
        ln -sf $crate/lib/* $out/lib/rustlib/${platform.triple}/lib/
      done
    ''
