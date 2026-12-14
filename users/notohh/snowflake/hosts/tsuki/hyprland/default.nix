{ lib, ... }:
{
  programs.hyprland = {
    enable = true;
    withUWSM = true;
  };
  environment.etc =
    let
      lua = [
        ./lua/settings.lua
        ./lua/hyprland.lua
        ./lua/animation.lua
        ./lua/binds.lua
        ./lua/rules.lua
      ];
    in
    builtins.listToAttrs (
      map (e: {
        name = "xdg/hypr/${lib.baseNameOf e}";
        value = {
          source = e;
        };
      }) lua
    );
}
