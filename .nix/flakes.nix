# Helpers for modules whose code expects flake inputs, built from pins without flake-compat.
{
  lib,
  nixpkgs,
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
in {
  inherit sourceInfo call;

  # nixpkgs' own flake.nix gives lib.nixosSystem. Its legacyPackages are pkgsFor, so a module that
  # reads them shares the workspace's one nixpkgs per system.
  nixpkgs = let
    flake = call nixpkgs {};
  in
    flake // {legacyPackages = flake.legacyPackages // pkgsFor;};
}
