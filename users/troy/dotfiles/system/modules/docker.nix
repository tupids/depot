{
  config,
  lib,
  ...
}: let
  cfg = config.modules.docker;
  # Written as `${XDG_RUNTIME_DIR}`, the form that a shell and environment.d both expand.
  socketVariables = {
    DOCKER_HOST = "unix://\${XDG_RUNTIME_DIR}/docker.sock";
    CONTAINERD_ADDRESS = "\${XDG_RUNTIME_DIR}/docker/containerd/containerd.sock";
  };
in {
  options.modules.docker = {
    enable = lib.mkEnableOption "rootless Docker";
  };

  config = lib.mkIf cfg.enable {
    virtualisation.docker.rootless = {
      enable = true;
      daemon.settings = {
        registry-mirrors = ["https://mirror.gcr.io"];
        features = {
          buildkit = true;
          containerd-snapshotter = true;
          cdi = true;
        };
      };
    };

    hardware.nvidia-container-toolkit.enable = config.modules.nvidia.enable;

    # Shells get these from /etc/set-environment. systemd --user reads environment.d, which
    # gives them to the services it starts. pam_env cannot set them, because it runs before
    # pam_systemd sets XDG_RUNTIME_DIR, so they are left out of environment.sessionVariables.
    environment.variables = socketVariables;
    environment.etc."environment.d/60-docker.conf".text =
      lib.concatLines (lib.mapAttrsToList (name: value: "${name}=${value}") socketVariables);
  };
}
