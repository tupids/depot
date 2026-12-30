{
  pkgs,
  variables,
  ...
}: {
  imports = [
    ./presets/server.nix
  ];

  modules = {
    docker.enable = true;
    nvidia.enable = true;
    swap.enable = true;
    vscode-server.enable = true;
    raid = {
      enable = true;
      rootMdUuid = "f08a4387:654ce14d:b1524993:54e04c78";
    };
    luks = {
      enable = true;
      device = "/dev/md0";
    };
    lanzaboote = {
      enable = true;
      espLabels = ["efi1" "efi2" "efi3" "efi4" "efi5" "efi6"];
    };
  };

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

  # This server has a BOND LACP connection
  networking.networkmanager = {
    ensureProfiles.profiles = {
      "Bond connection 1" = {
        bond = {
          miimon = "100";
          mode = "802.3ad";
          xmit_hash_policy = "layer3+4";
        };
        connection = {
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
      "bond0 port 1" = {
        connection = {
          id = "bond0 port 1";
          type = "ethernet";
          interface-name = "enp133s0f0np0";
          controller = "bond0";
          port-type = "bond";
        };
      };
      "bond0 port 2" = {
        connection = {
          id = "bond0 port 2";
          type = "ethernet";
          interface-name = "enp133s0f1np1";
          controller = "bond0";
          port-type = "bond";
        };
      };
      "bond0 port 3" = {
        connection = {
          id = "bond0 port 3";
          type = "ethernet";
          interface-name = "enp133s0f2np2";
          controller = "bond0";
          port-type = "bond";
        };
      };
      "bond0 port 4" = {
        connection = {
          id = "bond0 port 4";
          type = "ethernet";
          interface-name = "enp133s0f3np3";
          controller = "bond0";
          port-type = "bond";
        };
      };
    };
  };

  system.stateVersion = "25.05";
}
