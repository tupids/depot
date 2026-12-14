# The cfg sets dependency tables are matched against: rustc's own, from
# nix/toolchain/targets.nix, or a platform's own `cfg` for a triple the table
# lacks.
{
  pkgs,
  lib,
  cargo-nix,
  source,
  workspace,
  crossRunner,
  onArm,
  prints,
  fails,
  platformsOf,
  ...
}: let
  crates = arguments: (workspace.crates ({package = "app";} // arguments)).transitive;
  hostTriple = "x86_64-unknown-linux-gnu";
  printed = cargo-nix.targets.${hostTriple};
  # A target nixpkgs' rustc does not know, described as a whole value made
  # from one it does, and the host's own set replaced.
  configured = platformsOf {
    inherit pkgs;
    host.cfg = printed // {values = printed.values // {target_vendor = ["replaced"];};};
    targets.custom = {
      triple = "x86_64-custom-linux-gnu";
      cfg = printed // {names = printed.names ++ ["custom_platform"];};
    };
  };
in {
  facts = {
    "a key only rustc's set has selects a dependency" = crates {} ? "atomic-0.1.0";
    "the table has the triples rustc knows" = cargo-nix.targets ? "aarch64-apple-darwin";
    "a triple the table lacks is refused" =
      fails
      (platformsOf {
        inherit pkgs;
        targets.nonsense.triple = "nonsense-unknown-nowhere";
      }).targets.nonsense.cfg;
    "a cfg value describes a triple the table lacks" = lib.elem "custom_platform" configured.targets.custom.cfg.names;
    "a cfg value replaces the table's entry" = configured.host.cfg.values.target_vendor == ["replaced"];
    "a cfg value is not merged with another" =
      fails
      (platformsOf {
        inherit pkgs;
        imports = [{host.cfg = printed;}];
        host.cfg = printed // {names = [];};
      }).host.cfg;
    # nixpkgs' platform data has no `target_has_atomic`, so the table in
    # atomic.toml only matches against rustc's own cfg set.
    "a configuration table is matched against rustc's cfg" = let
      configured = cargo-nix.fromCargoLock {
        src = source;
        cargoNix = source + "/Cargo.nix";
        toolchain = {
          inherit pkgs;
          cargoConfig = ./atomic.toml;
        };
      };
    in
      builtins.elem "atomic_flags" (configured.build {package = "app";}).bins.app.rustcArgs;
  };

  # `wide` is for targets with neon, which aarch64 has and x86_64 lacks.
  crossFacts."another target gets its own keys" = (workspace.toolchain.cross.crates {package = "app";}).transitive ? "wide-0.1.0" == !onArm;

  checks.runs = prints "${workspace.build {package = "app";}}/bin/app" (
    if onArm
    then "atomic wide"
    else "atomic"
  );

  # The table and rustcCfg parse rustc's output the same way. rustcCfg runs rustc during
  # evaluation, and as a fact that build would be needed just to list the checks.
  ifdChecks.rustc-cfg-ifd = assert lib.assertMsg (cargo-nix.rustcCfg {
      inherit pkgs;
      inherit (pkgs) rustc;
      triple = hostTriple;
    }
    == printed) "rustcCfg and the table differ for ${hostTriple}";
    pkgs.runCommand "rustc-cfg-ifd" {} "touch $out";

  crossChecks.runs =
    prints "${crossRunner} ${workspace.toolchain.cross.build {
      package = "app";
    }}/bin/app" (
      if onArm
      then "atomic"
      else "atomic wide"
    );

  oracle = [
    {arguments.packages = ["app"];}
    {
      arguments.packages = ["app"];
      cross = true;
    }
  ];
}
