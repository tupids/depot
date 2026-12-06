{
  config,
  lib,
  ...
}: let
  cfg = config.modules.mac-builder;
  # nix-daemon runs as root and cannot use the YubiKey behind gpg-agent, so each host has its own
  # key. Create it once with `sudo ssh-keygen -t ed25519 -N "" -f /etc/nix/mac-builder_ed25519`
  # and add the .pub line to builderKeys in system/mac.nix.
  sshKey = "/etc/nix/mac-builder_ed25519";
in {
  options.modules.mac-builder = {
    enable = lib.mkEnableOption "the rented Mac mini (Apple M6, 12 cores, 16 GB) as an aarch64-darwin remote builder";
  };

  config = lib.mkIf cfg.enable {
    nix = {
      distributedBuilds = true;
      buildMachines = [
        {
          hostName = "mac-builder";
          protocol = "ssh-ng";
          systems = ["aarch64-darwin"];
          inherit sshKey;
          # 16 GB of memory runs out before 12 cores do on big Rust or C++ builds.
          maxJobs = 4;
          supportedFeatures = ["big-parallel"];
        }
      ];
      # The Mac fetches from caches itself instead of receiving every dependency over the tunnel.
      settings.builders-use-substitutes = true;
    };

    # The rental reaches the Mac only through its gateway's forwarded port.
    programs.ssh.extraConfig = ''
      Host mac-builder
        HostName gate1.rentamac.io
        Port 22427
        User rentamac
        IdentityFile ${sshKey}
        IdentitiesOnly yes
    '';

    programs.ssh.knownHosts.mac-builder = {
      hostNames = ["[gate1.rentamac.io]:22427"];
      publicKey = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAICPENJsn+6UqV6CBq/GDgE2XOpSTs57Vfiz4F2taifjR";
    };
  };
}
