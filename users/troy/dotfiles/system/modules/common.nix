{
  pkgs,
  lib,
  buildName,
  variables,
  ...
}: {
  config = {
    nix = {
      channel.enable = false;
      settings.experimental-features = ["nix-command" "flakes"];
      settings.trusted-users = ["@wheel" "root"];
      gc = {
        automatic = true;
        dates = "weekly";
        options = "--delete-older-than 14d";
      };
      # Timer instead of auto-optimise-store so builds don't pay the hardlinking cost.
      optimise.automatic = true;
    };

    hardware.enableAllFirmware = lib.mkDefault true;
    # Below mkDefault so hardware modules (e.g. x1e-nixos-config) can set their own.
    boot.kernelPackages = lib.mkOverride 1001 pkgs.linuxPackages_latest;

    # The justfile at the top of the dotfiles runs it with this machine's configuration.
    programs.nh.enable = true;

    environment.systemPackages = with pkgs; [
      (noDesktopEntry neovim)
      git
      coreutils
    ];

    # No "NixOS Manual" launcher entry.
    documentation.nixos.enable = false;

    services.fwupd.enable = lib.mkDefault true;
    networking.networkmanager.enable = lib.mkDefault true;
    networking.hostName = lib.mkDefault "${variables.username}-${buildName}";
  };
}
