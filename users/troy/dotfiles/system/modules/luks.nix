{
  config,
  lib,
  ...
}: let
  cfg = config.modules.luks;
in {
  options.modules.luks = {
    enable = lib.mkEnableOption "a LUKS volume under the root filesystem, with LVM on top, that the TPM unlocks";

    device = lib.mkOption {
      type = lib.types.str;
      example = "/dev/md0";
      description = "Block device that holds the LUKS volume.";
    };
  };

  config = lib.mkIf cfg.enable {
    boot.initrd.services.lvm.enable = true;
    boot.initrd.luks.devices.cryptroot = {
      inherit (cfg) device;
      allowDiscards = true;
      # Unlock order: TPM2 (pcrlock policy from lanzaboote measured boot, hands-free
      # on an untampered boot chain), then the YubiKey (FIDO2), then after 10s the
      # passphrase prompt. Enroll once, after a rebuild so the policy is current:
      #   systemd-cryptenroll --tpm2-device=auto --tpm2-pcrlock=/var/lib/systemd/pcrlock.json <device>
      #   systemd-cryptenroll --fido2-device=auto <device>
      crypttabExtraOpts = ["tpm2-device=auto" "fido2-device=auto" "token-timeout=10"];
    };
  };
}
