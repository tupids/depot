{ inputs, ... }:
{
  imports = [ inputs.flake-parts.flakeModules.easyOverlay ];

  perSystem =
    { config, pkgs, ... }:
    {
      overlayAttrs = {
        inherit (config.packages)
          awakened-poe-trade
          exiled-exchange-2
          ;
      };
      packages = import ./.. { inherit pkgs; };
    };
}
