# Helpers for modules whose code expects flake inputs, built from pins.
{
  lib,
  nixpkgs,
  flake-compat,
  pkgsFor,
}: let
  # npins records no commit date, so the date falls back to the epoch. A flake input (the
  # flake's own `nixpkgs` override) already carries its rev and date.
  sourceInfo = src: let
    rev = src.rev or src.revision or null;
  in
    {
      lastModified = src.lastModified or 0;
      lastModifiedDate = src.lastModifiedDate or "19700101000000";
    }
    // lib.optionalAttrs (rev != null) {
      inherit rev;
      shortRev = builtins.substring 0 7 rev;
    }
    // {inherit (src) outPath;};

  # Calls a pinned flake's flake.nix with the inputs given here, as `follows` would. Inputs that are
  # not given are missing, since the pin's flake.lock is never read.
  call = src: inputs: let
    info = sourceInfo src;
    self =
      (import "${src}/flake.nix").outputs (inputs // {inherit self;})
      // info
      // {
        sourceInfo = info;
        _type = "flake";
      };
  in
    self;

  # YYYYMMDDHHMMSS from Unix seconds, the form of the lastModifiedDate that fetchTree returns. The
  # date part is civil_from_days from https://howardhinnant.github.io/date_algorithms.html.
  formatDate = t: let
    pad = lib.fixedWidthNumber 2;
    z = t / 86400 + 719468;
    era = z / 146097;
    doe = z - era * 146097;
    yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    mp = (5 * doy + 2) / 153;
    d = doy - (153 * mp + 2) / 5 + 1;
    m =
      if mp < 10
      then mp + 3
      else mp - 9;
    y =
      yoe
      + era * 400
      + (
        if m <= 2
        then 1
        else 0
      );
    s = lib.mod t 86400;
  in "${toString y}${pad m}${pad d}${pad (s / 3600)}${pad (lib.mod s 3600 / 60)}${pad (lib.mod s 60)}";

  # Calls a pinned flake through flake-compat, so the pin's flake.lock is read. Its locked GitHub
  # inputs are fetched with fetchTarball, which takes them from a substituter that has them, and
  # every NixOS/nixpkgs input in the lock becomes the workspace's nixpkgs.
  compat = assert formatDate 1700000000 == "20231114221320";
    src: let
      fetch = info:
        if (info.type or null) == "github" && info ? narHash
        then
          # Locks spell the owner both NixOS and nixos.
          if lib.toLower info.owner == "nixos" && lib.toLower info.repo == "nixpkgs"
          then sourceInfo nixpkgs
          else {
            outPath = fetchTarball {
              url = "https://${info.host or "github.com"}/${info.owner}/${info.repo}/archive/${info.rev}.tar.gz";
              sha256 = info.narHash;
            };
            inherit (info) rev narHash lastModified;
            shortRev = builtins.substring 0 7 info.rev;
            lastModifiedDate = formatDate info.lastModified;
          }
        else fetchTree info;
    in
      (scopedImport {builtins = builtins // {fetchTree = fetch;};} "${flake-compat}/default.nix" {inherit src;}).defaultNix;
in {
  inherit sourceInfo call compat;

  # nixpkgs' own flake.nix gives lib.nixosSystem. Its legacyPackages are pkgsFor, so a module that
  # reads them shares the workspace's one nixpkgs per system.
  nixpkgs = let
    flake = call nixpkgs {};
  in
    flake // {legacyPackages = flake.legacyPackages // pkgsFor;};
}
