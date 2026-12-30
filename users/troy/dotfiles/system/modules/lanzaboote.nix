{
  config,
  lib,
  pkgs,
  ...
}: let
  cfg = config.modules.lanzaboote;
  mountPoints = map (label: "/boot/${label}") cfg.espLabels;
  espOptions = ["fmask=0077" "dmask=0077" "uid=0" "gid=0"];
in {
  options.modules.lanzaboote = {
    enable = lib.mkEnableOption "Secure Boot and measured boot with lanzaboote, on the ESP of every disk";

    espLabels = lib.mkOption {
      type = lib.types.nonEmptyListOf lib.types.str;
      example = ["efi1" "efi2"];
      description = ''
        Filesystem labels of the ESPs, one per disk. Each is mounted at
        `/boot/<label>` and gets the boot files, so the machine starts from
        any of the disks.
      '';
    };
  };

  config = lib.mkIf cfg.enable {
    boot.loader.systemd-boot.enable = lib.mkForce false;
    boot.loader.efi.canTouchEfiVariables = true;
    boot.loader.efi.efiSysMountPoint = lib.head mountPoints;
    # lanzaboote signs with the keys in pkiBundle and fails when they are missing.
    # Create them with `sbctl create-keys` before the first install.
    boot.lanzaboote = {
      enable = true;
      pkiBundle = "/var/lib/sbctl";
      extraEfiSysMountPoints = lib.tail mountPoints;
      # systemd-pcrlock allows at most 4 generations on an ESP, and lanzaboote asserts it with measured boot on.
      configurationLimit = 4;
      measuredBoot = {
        enable = true;
        pcrs = [
          0
          4
          7
        ];
      };
    };

    environment.systemPackages = [
      pkgs.sbctl
    ];

    systemd.services.systemd-boot-random-seed.serviceConfig.ExecStart =
      [""]
      ++ map (mountPoint: "${pkgs.systemd}/bin/bootctl --graceful --esp-path=${mountPoint} random-seed") mountPoints;

    fileSystems = lib.listToAttrs (map (label:
        lib.nameValuePair "/boot/${label}" {
          device = "/dev/disk/by-label/${label}";
          fsType = "vfat";
          options = espOptions;
        })
      cfg.espLabels);

    systemd.services.bind-boot-efi = {
      description = "Mount /boot/efi to the ESP that was actually booted";
      wantedBy = ["local-fs.target"];
      before = ["local-fs.target"];

      unitConfig = {
        DefaultDependencies = false;
      };

      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        ExecStart = pkgs.writeShellScript "mount-boot-efi" ''
          set -eu

          LOADER_VAR=/sys/firmware/efi/efivars/LoaderDevicePartUUID-4a67b082-0a4c-41cf-b6c7-440b29bb8c4f

          if [ ! -r "$LOADER_VAR" ]; then
            echo "LoaderDevicePartUUID not available at $LOADER_VAR" >&2
            exit 1
          fi

          # Strip 4-byte EFI variable attribute header, decode UTF-16LE to ASCII, lowercase
          booted_partuuid=$(${pkgs.coreutils}/bin/tail -c +5 "$LOADER_VAR" \
            | ${pkgs.coreutils}/bin/tr -d '\0' \
            | ${pkgs.gawk}/bin/awk '{print tolower($0)}')

          if [ -z "$booted_partuuid" ]; then
            echo "Could not decode booted PARTUUID from $LOADER_VAR" >&2
            exit 1
          fi

          device=/dev/disk/by-partuuid/$booted_partuuid

          # Wait briefly for udev to populate the symlink
          for _ in 1 2 3 4 5; do
            [ -e "$device" ] && break
            sleep 1
          done

          if [ ! -e "$device" ]; then
            echo "Device $device not found for booted PARTUUID $booted_partuuid" >&2
            exit 1
          fi

          echo "Booted PARTUUID: $booted_partuuid"
          echo "Mounting $device at /boot/efi"

          ${pkgs.coreutils}/bin/mkdir -p /boot/efi
          if ${pkgs.util-linux}/bin/mountpoint -q /boot/efi; then
            ${pkgs.util-linux}/bin/umount /boot/efi
          fi
          ${pkgs.util-linux}/bin/mount -t vfat \
            -o ${lib.concatStringsSep "," espOptions} \
            "$device" /boot/efi
        '';
        ExecStop = pkgs.writeShellScript "unmount-boot-efi" ''
          ${pkgs.util-linux}/bin/umount /boot/efi || true
        '';
      };
    };
  };
}
