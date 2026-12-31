# Cabin: Troy's panels for COSMIC (quick settings, the date menu, the System
# panel), laid out once and for all. Built from ./cabin, this repo's own
# crate. cabind runs with the graphical session and draws every panel; the
# panel's buttons (cabin-applet) and cabinctl reach it on the session bus.
{
  config,
  lib,
  pkgs,
  ...
}: let
  cfg = config.modules.cabin;
  cabin = pkgs.callPackage ./cabin/package.nix {};
  # The names the file explorer answers to on the session bus.
  fileNames = ["dev.troy.Cabin.Files" "org.freedesktop.FileManager1" "org.freedesktop.impl.portal.desktop.cabin"];
in {
  options.modules.cabin = {
    enable = lib.mkEnableOption "Cabin, the COSMIC panels";
    package = lib.mkOption {
      type = lib.types.package;
      default = cabin;
      readOnly = true;
      description = "The built crate: the daemon, the panel buttons, cabinctl, the graphics logout dialog and the pinentry.";
    };
  };

  config = lib.mkIf cfg.enable {
    home.packages = [cabin];

    systemd.user.services.cabind = {
      Unit = {
        Description = "Cabin: the COSMIC panels' daemon";
        PartOf = ["graphical-session.target"];
        After = ["graphical-session.target"];
      };
      Service = {
        Type = "dbus";
        BusName = "dev.troy.Cabin";
        ExecStart = "${cabin}/bin/cabind";
        Restart = "on-failure";
        RestartSec = 2;
      };
      Install.WantedBy = ["graphical-session.target"];
    };

    # The session bus starts it (through systemd) on the first call, should
    # a panel button ask before the session has.
    xdg.dataFile =
      {
        "dbus-1/services/dev.troy.Cabin.service".source = "${cabin}/share/dbus-1/services/dev.troy.Cabin.service";
        # Ours over COSMIC's: xdg-desktop-portal reads the user's portals too.
        "xdg-desktop-portal/portals/cabin.portal".source = "${cabin}/share/xdg-desktop-portal/portals/cabin.portal";
      }
      // lib.listToAttrs (map (name:
          lib.nameValuePair "dbus-1/services/${name}.service" {
            source = "${cabin}/share/dbus-1/services/${name}.service";
          })
        fileNames);

    # The file explorer (replacing COSMIC Files): one process for every
    # window and the Open/Save dialogs, up with the session so a window opens
    # at once; the bus starts it too if it's down. Apps it opens run in
    # scopes of their own, so restarting it closes only its windows.
    systemd.user.services.cabin-files = {
      Unit = {
        Description = "Cabin: the file explorer";
        PartOf = ["graphical-session.target"];
        After = ["graphical-session.target"];
      };
      Service = {
        Type = "dbus";
        BusName = "dev.troy.Cabin.Files";
        ExecStart = "${cabin}/bin/cabin-files --service";
        Restart = "on-failure";
        RestartSec = 2;
      };
      Install.WantedBy = ["graphical-session.target"];
    };

    # Folders and drives open in it (xdg-open, every app's "open folder"),
    # and so do archives (browsed as folders) and disk images (mounted):
    # the types its desktop entry lists (data/dev.troy.Cabin.Files.desktop.in).
    xdg.mimeApps.defaultApplications = lib.genAttrs [
      "inode/directory"
      "inode/mount-point"
      "application/zip"
      "application/x-7z-compressed"
      "application/x-tar"
      "application/x-compressed-tar"
      "application/x-zstd-compressed-tar"
      "application/x-xz-compressed-tar"
      "application/x-bzip2-compressed-tar"
      "application/x-lz4-compressed-tar"
      "application/gzip"
      "application/zstd"
      "application/x-xz"
      "application/x-bzip2"
      "application/x-lz4"
      "application/x-brotli"
      "application/vnd.efi.iso"
      "application/x-cd-image"
      "application/vnd.efi.img"
      "application/vnd.squashfs"
    ] (_: "dev.troy.Cabin.Files.desktop");

    # Apps' Open and Save dialogs from it. These files replace the system's
    # cosmic-portals.conf, so its lines are copied (as NixOS writes them);
    # the plain portals.conf is what the portal reads if it was started
    # without the desktop's name (it once was, and fell back to COSMIC's).
    xdg.configFile = lib.genAttrs ["xdg-desktop-portal/cosmic-portals.conf" "xdg-desktop-portal/portals.conf"] (_: {
      text = ''
        [preferred]
        default=cosmic;gtk;
        org.freedesktop.impl.portal.Secret=oo7-portal;gnome-keyring;
        org.freedesktop.impl.portal.FileChooser=cabin;
      '';
    });
  };
}
