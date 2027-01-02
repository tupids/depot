{
  config,
  lib,
  pkgs,
  ...
}: let
  cfg = config.modules.nvidia;
in {
  options.modules.nvidia = {
    enable = lib.mkEnableOption "nvidia GPU support";

    open = lib.mkOption {
      type = lib.types.bool;
      default = true;
      description = "Use NVIDIA's open kernel modules (Turing and newer only)";
    };

    package = lib.mkOption {
      type = lib.types.nullOr lib.types.package;
      default = null;
      description = "Override hardware.nvidia.package (for example legacy_580 on Pascal GPUs)";
    };

    switchable = lib.mkEnableOption "switching the dGPU off and on with supergfxd (Hybrid/Integrated)";
  };

  config = lib.mkIf cfg.enable {
    hardware.nvidia = {
      inherit (cfg) open;
      package = lib.mkIf (cfg.package != null) cfg.package;
      # From 620.73.04 the driver leaves runtime D3 off on this laptop unless it is asked for.
      # /proc/driver/nvidia/gpus/*/power then reports "Runtime D3 status: Disabled by default"
      # and the card never suspends. The driver takes a value that is set here as it is
      # (rmReadAndParseDynamicPowerRegkey in its dynamic-power.c).
      moduleParams = lib.mkIf cfg.switchable {nvidia.NVreg_DynamicPowerManagement = "0x02";};
      nvidiaSettings = false; # X11 settings GUI; useless on Wayland
      # nvidia-vaapi-driver calls cuInit as soon as anything probes VA-API on the
      # dGPU's render node (OBS does on every start), waking it from D3cold. The
      # iGPU's VA-API covers video; NVENC/NVDEC don't go through VA-API.
      videoAcceleration = false;
      modesetting.enable = true;
      # supergfxd must be able to unload the driver, which persistenced prevents.
      nvidiaPersistenced = !cfg.switchable;
    };

    # With NVreg_DynamicPowerManagement set, the driver no longer allows runtime suspend itself.
    # These are the rules from the "PCI-Express Runtime D3 (RTD3) Power Management" chapter of
    # NVIDIA's README, which nixpkgs only adds with PRIME offload configured.
    services.udev.extraRules = lib.mkIf cfg.switchable ''
      ACTION=="bind", SUBSYSTEM=="pci", ATTR{vendor}=="0x10de", ATTR{class}=="0x030000", TEST=="power/control", ATTR{power/control}="auto"
      ACTION=="bind", SUBSYSTEM=="pci", ATTR{vendor}=="0x10de", ATTR{class}=="0x030200", TEST=="power/control", ATTR{power/control}="auto"
      ACTION=="unbind", SUBSYSTEM=="pci", ATTR{vendor}=="0x10de", ATTR{class}=="0x030000", TEST=="power/control", ATTR{power/control}="on"
      ACTION=="unbind", SUBSYSTEM=="pci", ATTR{vendor}=="0x10de", ATTR{class}=="0x030200", TEST=="power/control", ATTR{power/control}="on"
    '';

    services.xserver.videoDrivers = ["nvidia"];

    # supergfxctl -m Integrated removes the dGPU from the PCI bus (truly off);
    # -m Hybrid brings it back. Either switch takes effect at the next logout.
    services.supergfxd = lib.mkIf cfg.switchable {
      enable = true;
      settings = {
        mode = "Hybrid";
        vfio_enable = false;
        vfio_save = false;
        always_reboot = false;
        no_logind = false;
        logout_timeout_s = 180;
        hotplug_type = "None";
      };
    };

    # The driver runtime-suspends the dGPU (D3cold) when idle. Merely enumerating
    # the NVIDIA Vulkan ICD resumes it, which blocks every GTK4 / Chromium process
    # for ~2.3s on its first window even though they render on the iGPU. Hide the
    # ICD from the session by default; `nvidia-offload <cmd>` (or
    # `nvidia-offload %command%` in Steam launch options) opts a program back in.
    # Likewise glvnd tries EGL vendors in file order and NVIDIA sorts first, so
    # every EGL app (GTK4, Ghostty, Electron) would otherwise create its GL context
    # on the dGPU and keep it awake. List Mesa first; nvidia-offload reverses it.
    environment.sessionVariables = {
      VK_LOADER_DRIVERS_DISABLE = "nvidia*";
      __EGL_VENDOR_LIBRARY_FILENAMES = lib.concatStringsSep ":" [
        "/run/opengl-driver/share/glvnd/egl_vendor.d/50_mesa.json"
        "/run/opengl-driver/share/glvnd/egl_vendor.d/10_nvidia.json"
      ];
    };

    environment.systemPackages = [
      (pkgs.writeShellScriptBin "nvidia-offload" ''
        # Cabin's apps (and terminals) inherit its select list and layer
        # list, which keep NVIDIA out (cabin's prefer_integrated_gpu).
        unset VK_LOADER_DRIVERS_DISABLE VK_LOADER_DRIVERS_SELECT VK_LOADER_LAYERS_DISABLE
        export __EGL_VENDOR_LIBRARY_FILENAMES=/run/opengl-driver/share/glvnd/egl_vendor.d/10_nvidia.json:/run/opengl-driver/share/glvnd/egl_vendor.d/50_mesa.json
        export __NV_PRIME_RENDER_OFFLOAD=1
        export __NV_PRIME_RENDER_OFFLOAD_PROVIDER=NVIDIA-G0
        export __GLX_VENDOR_LIBRARY_NAME=nvidia
        export __VK_LAYER_NV_optimus=NVIDIA_only
        exec "$@"
      '')
    ];
  };
}
