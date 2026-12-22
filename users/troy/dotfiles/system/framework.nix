{
  config,
  options,
  pkgs,
  lib,
  ...
}: {
  imports = [
    ./presets/desktop.nix
  ];

  modules = {
    desktop.sessions = ["cosmic"];
    nvidia = {
      enable = true;
      switchable = true;
    };
    raid = {
      enable = true;
      rootMdUuid = "cb37143d:d9cb8ef8:f0081246:a0716c23";
    };
    fw16-kbd-uleds.enable = true;
    cabin-ec.enable = true;
    caddy = {
      enable = true;
      caCertFile = ../static/localhost-ca.crt;
      caKeyFile = config.sops.secrets."caddy/ca-key".path;
      sites.penpot = 9001;
    };
    home-manager.extraGroups = ["plugdev"];
    dns.enable = false;
  };

  # For cargo-nix's dynamic-derivation mode. All three features are
  # experimental, and `recursive-nix` lets a build call Nix itself.
  nix.settings = {
    experimental-features = ["dynamic-derivations" "ca-derivations" "recursive-nix"];
    extra-system-features = ["recursive-nix"];
  };

  # fwupd's synaptics_cape plugin probes the Audio Expansion Card (32ac:0010) over HID
  # to read its firmware version; the card's firmware does not answer and hangs until
  # power-cycled (kernel logs "cannot get freq ... err -110"). No LVFS firmware exists
  # for the card, so disabling the plugin loses nothing.
  services.fwupd.daemonSettings.DisabledPlugins = ["synaptics_cape"];

  services.colord.enable = true;
  environment.etc."color/icc/BOE_CQ_______NE160QDM_NZ6.icc".source = ../static/BOE_CQ_______NE160QDM_NZ6.icc;

  sops = {
    defaultSopsFile = ../secrets/framework.yaml;
    age.sshKeyPaths = ["/etc/ssh/ssh_host_ed25519_key"];
    secrets."caddy/ca-key" = {
      owner = config.services.caddy.user;
      group = config.services.caddy.group;
      mode = "0400";
      restartUnits = ["caddy.service"];
    };
  };

  programs.steam = {
    enable = true;
    # Steam passes its environment to every game it launches, so re-expose the
    # NVIDIA Vulkan ICD (hidden session-wide by modules/nvidia.nix) and pin
    # Vulkan to the dGPU here. GL is left alone so the Steam client itself keeps
    # rendering on the iGPU; native OpenGL games can use `nvidia-offload %command%`.
    package = pkgs.steam.override {
      extraProfile = ''
        unset VK_LOADER_DRIVERS_DISABLE
        export __NV_PRIME_RENDER_OFFLOAD=1
        export __VK_LAYER_NV_optimus=NVIDIA_only
      '';
    };
  };

  boot.initrd.services.lvm.enable = true;
  boot.initrd.luks.devices.cryptroot = {
    device = "/dev/md0";
    allowDiscards = true;
    # Unlock order: TPM2 (pcrlock policy from lanzaboote measured boot, hands-free
    # on an untampered boot chain), then the YubiKey (FIDO2), then after 10s the
    # passphrase prompt. Enroll once, after a rebuild so the policy is current:
    #   systemd-cryptenroll --tpm2-device=auto --tpm2-pcrlock=/var/lib/systemd/pcrlock.json /dev/md0
    #   systemd-cryptenroll --fido2-device=auto /dev/md0
    crypttabExtraOpts = ["tpm2-device=auto" "fido2-device=auto" "token-timeout=10"];
  };

  fileSystems."/" = {
    device = "/dev/disk/by-label/nixos";
    fsType = "xfs";
  };

  # The charge limit as BAT1's charge_control_end_threshold, so UPower (and the
  # cabin Battery menu) can stop charging at 80 %: framework-laptop-kmod drives
  # the Framework EC's own limit command, the one the BIOS setting and
  # framework_tool use. Not the in-kernel cros_charge_control (left to stand
  # aside, its default on Framework laptops): on BIOS 03.05 the EC turns that
  # driver's charge sustainer back off, and the battery charged to 100 % with
  # the limit on. UPower writes the limit again each boot.
  # The module's keyboard LED is left out: the FW16 keyboard is a USB module
  # (fw16-kbd-uleds gives its light), and a second kbd_backlight LED would
  # compete for UPower's keyboard backlight.
  boot.extraModulePackages = [
    (config.boot.kernelPackages.framework-laptop-kmod.overrideAttrs (old: {
      postPatch =
        (old.postPatch or "")
        + ''
          substituteInPlace framework_laptop.c \
            --replace-fail 'ret = devm_led_classdev_register(&pdev->dev, &data->kb_led);' 'ret = 0;'
        '';
    }))
  ];
  boot.kernelModules = ["framework_laptop"];
  # It looks for the EC once, when it loads, so the EC driver must be up first.
  boot.extraModprobeConfig = ''
    softdep framework_laptop pre: cros_ec_lpcs
  '';

  # For building the arm builder system of infrastructure/ci on this machine.
  boot.binfmt.emulatedSystems = ["aarch64-linux"];

  # Night light (the cabin Display menu switches it): no password for wheel.
  programs.cosmic-nightlight.enable = true;
  # Upstream reads its git crates (libcosmic and co.) with allowBuiltinFetchGit,
  # which fetches all 53 twice (app and helper) each time the system evaluates.
  # Vendor them in one hashed build instead; bump the hash with the input.
  programs.cosmic-nightlight.package = options.programs.cosmic-nightlight.package.default.override {
    rustPlatform =
      pkgs.rustPlatform
      // {
        buildRustPackage = args:
          pkgs.rustPlatform.buildRustPackage (removeAttrs args ["cargoLock"]
            // {cargoHash = "sha256-hNKbWfVLvsrk7fO2J+ML6seGNmaQ8VBvlW1aDyxc1c4=";});
      };
  };

  services.automatic-timezoned.enable = true;
  services.geoclue2 = {
    enable = true;
    # The cabin clock asks for the location for its weather. COSMIC runs no
    # GeoClue agent to ask the user, so the clock is allowed as a system app.
    appConfig."dev.troy.Cabin.Clock" = {
      isAllowed = true;
      isSystem = true;
    };
  };

  boot.loader.systemd-boot.enable = lib.mkForce false;
  boot.loader.efi.canTouchEfiVariables = true;
  boot.loader.efi.efiSysMountPoint = "/boot/efi1";
  boot.lanzaboote = {
    enable = true;
    pkiBundle = "/var/lib/sbctl";
    extraEfiSysMountPoints = [
      "/boot/efi2"
    ];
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

  systemd.services.systemd-boot-random-seed.serviceConfig.ExecStart = [
    ""
    "${pkgs.systemd}/bin/bootctl --graceful --esp-path=/boot/efi1 random-seed"
    "${pkgs.systemd}/bin/bootctl --graceful --esp-path=/boot/efi2 random-seed"
  ];

  fileSystems."/boot/efi1" = {
    device = "/dev/disk/by-label/efi1";
    fsType = "vfat";
    options = ["fmask=0077" "dmask=0077" "uid=0" "gid=0"];
  };

  fileSystems."/boot/efi2" = {
    device = "/dev/disk/by-label/efi2";
    fsType = "vfat";
    options = ["fmask=0077" "dmask=0077" "uid=0" "gid=0"];
  };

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
          -o fmask=0077,dmask=0077,uid=0,gid=0 \
          "$device" /boot/efi
      '';
      ExecStop = pkgs.writeShellScript "unmount-boot-efi" ''
        ${pkgs.util-linux}/bin/umount /boot/efi || true
      '';
    };
  };

  system.stateVersion = "25.11";
}
