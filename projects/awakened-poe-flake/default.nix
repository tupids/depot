{ pkgs }: {

  awakened-poe-trade = pkgs.callPackage ./pkgs/awakened-poe-trade.nix { };
  exiled-exchange-2 = pkgs.callPackage ./pkgs/exiled-exchange-2.nix { };
}
