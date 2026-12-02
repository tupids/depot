# Resolves features for the packages a call selects, together, the way cargo
# would for this call, and returns their crates.
{
  lib,
  data,
  # The workspace's `crates` module.
  cratesModule,
  # The toolchain platform the workspace builds for.
  platform,
  defaultProfile,
  remapMemberPaths,
  pipelining,
  coverage,
}: let
  mkSets = import ../crate/set.nix {inherit lib;};
  resolver = import ./features.nix {inherit lib;};
  selected = import ./select.nix {inherit lib data;};
  instrumented = import ./coverage.nix {inherit lib data;};
  crateOverrides = import ./crate-overrides.nix {inherit lib;};
  inherit (import ./arguments.nix {inherit lib;}) needsDev;

  # A target that builds std is compiled against the std built with the
  # call's profile. Each profile's std is built once and shared by every call
  # that uses it.
  sysrootOf = profile:
    platform.stdSysroot {
      profiles = data.profiles or {};
      inherit profile;
    };
  sysroots = lib.genAttrs (["dev" "release" "test" "bench"] ++ lib.attrNames (data.profiles or {})) sysrootOf;
in
  {
    features ? [],
    noDefaultFeatures ? false,
    # Every feature of the selected packages, as `--all-features`.
    allFeatures ? false,
    profile ? defaultProfile,
    ...
  } @ args: verb: let
    # The build machine's side keeps the normal std.
    toolchain =
      if platform ? stdSysroot
      then
        platform
        // {
          rustflags =
            platform.rustflags
            ++ [
              "--sysroot"
              "${sysroots.${profile} or (sysrootOf profile)}"
            ];
        }
      else platform;
    roots = selected args;
    everyFeature = lib.unique (lib.concatMap (root: lib.attrNames data.packages.${root}.features) roots);
    dev = needsDev verb args;
    resolution = resolver.resolve {
      inherit (data) packages;
      inherit
        roots
        noDefaultFeatures
        dev
        ;
      # A plain feature name goes to every selected package that has it.
      features = features ++ lib.optionals allFeatures everyFeature;
      inherit (toolchain) cfg;
      hostCfg = toolchain.host.cfg;
      version = data.resolver;
    };
    sets = mkSets {
      overlays =
        [
          (crateOverrides.overlay {
            inherit (data) packages;
            inherit cratesModule;
          })
        ]
        ++ lib.optional coverage instrumented;
      inherit
        data
        toolchain
        dev
        resolution
        profile
        remapMemberPaths
        pipelining
        ;
    };
    crates = map (root: sets.${resolution.rootCategories.${root}}.${root}) roots;
  in
    assert lib.assertMsg (!(args ? toolchain))
    "cargo-nix: a command takes no `toolchain`. Build for a target of the workspace's toolchain with `cargo.toolchain.<name>`, and change the toolchain with `cargo.extend { toolchain = …; }`."; {
      inherit toolchain resolution crates;
    }
