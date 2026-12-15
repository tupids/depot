{variables, ...}: let
  # The laptops' /etc/nix/mac-builder_ed25519.pub (system/modules/mac-builder.nix). They can run
  # nix-daemon and nothing else, so a leaked one gives no shell on the Mac.
  builderKeys = [
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOvcaf95joQWXdzNPRNieNid7KPuiCZ/pApJRmRRqcTy root@troy-framework"
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIJKx90KbwMssMud40lqM1MDjXbXRXqbvyRIZ+vm3hLhD erik-dev-gpu nix-builder"
  ];
in {
  system.stateVersion = 6;

  determinateNix.customSettings = {
    # ssh-ng builds from the laptops arrive as rentamac, and only trusted users may hand the daemon
    # unsigned paths.
    trusted-users = ["root" "rentamac"];
    extra-substituters = ["https://cache.tupids.dev"];
    extra-trusted-public-keys = ["tupids-cache:ictvPKcj2la3pJWzVugj2CgSArJN3bjyw083rKbA/L4="];
    # The disk is 256 GB, so builds collect garbage once less than 20 GB is free, up to 60 GB.
    min-free = 20 * 1024 * 1024 * 1024;
    max-free = 60 * 1024 * 1024 * 1024;
  };

  # The Determinate installer leaves a nix.custom.conf of two comment lines, which nix-darwin
  # refuses to replace unless it knows the file.
  environment.etc."nix/nix.custom.conf".knownSha256Hashes = ["3bd68ef979a42070a44f8d82c205cfd8e8cca425d91253ec2c10a88179bb34aa"];

  # nix-darwin adds these to the keys in ~/.ssh/authorized_keys, which stay as they are.
  users.users.rentamac = {
    home = "/Users/rentamac";
    openssh.authorizedKeys.keys =
      [variables.sshKeyPub]
      ++ [
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIJGXbvuRubZaKLZAzX7lBdnO6qLSW1gmkzDUiirY5XeX erikvandenberg81@gmail.com"
      ]
      ++ map (key: ''restrict,command="/nix/var/nix/profiles/default/bin/nix-daemon --stdio" ${key}'') builderKeys;
  };

  # deploy-rs activates over SSH without a password prompt. The rental's own agent has root anyway.
  security.sudo.extraConfig = ''
    rentamac ALL=(ALL) NOPASSWD: ALL
  '';

  # Indexing competes with builds for CPU and disk, and nobody searches this machine.
  system.activationScripts.postActivation.text = ''
    mdutil -a -i off >/dev/null
  '';
}
