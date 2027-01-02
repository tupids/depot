{
  config,
  pkgs,
  variables,
  ...
}: {
  imports = [
    ./presets/server.nix
  ];

  modules = {
    docker.enable = true;
    # The GTX 1080 is Pascal (GP104). NVIDIA's open kernel modules require Turing
    # or newer, and the 620+ driver branch dropped Pascal support.
    nvidia = {
      enable = true;
      open = false;
      package = config.boot.kernelPackages.nvidiaPackages.legacy_580;
    };
    swap.enable = true;
    vscode-server.enable = true;
    luks = {
      enable = true;
      device = "/dev/disk/by-partlabel/cryptroot";
    };
    lanzaboote = {
      enable = true;
      espLabels = ["efi1"];
    };
  };

  # Intel Arc VA-API, Quick Sync, and OpenCL userspace drivers.
  hardware.graphics.extraPackages = with pkgs; [
    intel-media-driver
    vpl-gpu-rt
    intel-compute-runtime
  ];

  # For cargo-nix's dynamic-derivation mode. All three features are
  # experimental, and `recursive-nix` lets a build call Nix itself.
  nix.settings = {
    experimental-features = ["dynamic-derivations" "ca-derivations" "recursive-nix"];
    extra-system-features = ["recursive-nix"];
  };

  # CPU
  hardware.cpu.amd.updateMicrocode = true;

  fileSystems."/" = {
    device = "/dev/disk/by-label/nixos";
    fsType = "xfs";
  };

  # deploy-rs activates over SSH without a password prompt. SETENV is what the wheel rule
  # already grants, and this rule replaces that one for the user.
  security.sudo.extraRules = [
    {
      users = [variables.username];
      commands = [
        {
          command = "ALL";
          options = ["NOPASSWD" "SETENV"];
        }
      ];
    }
  ];

  # The X710's firmware runs its own LLDP agent on each port, and the UniFi controller lists
  # every one as a client with a placeholder MAC such as 00:00:00:00:01:00.
  services.udev.extraRules = ''
    ACTION=="add", SUBSYSTEM=="net", DRIVERS=="i40e", RUN+="${pkgs.ethtool}/bin/ethtool --set-priv-flags $name disable-fw-lldp on"
  '';

  # LACP bond across all Intel X710 (i40e) ports. Matching by driver with
  # multi-connect keeps the bond working across PCI bus renumbering.
  networking.networkmanager = {
    ensureProfiles.profiles = {
      "Bond connection 1" = {
        bond = {
          miimon = "100";
          mode = "802.3ad";
          xmit_hash_policy = "layer3+4";
        };
        connection = {
          autoconnect-ports = 1;
          id = "Bond connection 1";
          interface-name = "bond0";
          type = "bond";
        };
        ipv4.method = "auto";
        ipv6 = {
          method = "auto";
          may-fail = true;
        };
      };
      "bond0 i40e ports" = {
        connection = {
          autoconnect-priority = 10;
          controller = "bond0";
          id = "bond0 i40e ports";
          multi-connect = 3;
          port-type = "bond";
          type = "ethernet";
        };
        match = {
          driver = "i40e;";
        };
      };
    };
  };

  system.stateVersion = "25.11";
}
