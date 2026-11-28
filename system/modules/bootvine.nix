{
  config,
  lib,
  ...
}: let
  cfg = config.modules.bootvine;
  bootvine = lib.getExe config.services.bootvine.package;
  consoleState = before: {
    ExecStartPre = "-${bootvine} ${before}";
    ExecStopPost = "-${bootvine} restore-console-state";
  };
in {
  options.modules.bootvine = {
    enable = lib.mkEnableOption "bootvine, a live tree of systemd jobs on the boot console";
  };

  config = lib.mkIf cfg.enable {
    # Both take the boot console: Plymouth's splash covers bootvine's tty12 and
    # its password agent takes the LUKS prompt first, leaving bootvine waiting.
    assertions = [
      {
        assertion = !config.modules.plymouth.enable;
        message = "modules.bootvine and modules.plymouth both take the boot console; enable only one.";
      }
    ];

    services.bootvine.enable = true;

    # bootvine 0.1.4 moved taking and restoring the console out of the viewer
    # into these commands, which its own units run (`bootvine install`) and
    # the nixpkgs module doesn't yet. Without take-shutdown-console the
    # shutdown tree is drawn on tty12 while the screen stays on systemd's status.
    # Drop this once nixos/modules/services/system/bootvine.nix has them.
    # The "-" keeps the viewer starting if one of them fails.
    systemd.services.bootvine.serviceConfig = consoleState "save-console-state";
    boot.initrd.systemd.services.bootvine.serviceConfig = consoleState "save-console-state";
    systemd.services.bootvine-shutdown.serviceConfig = consoleState "take-shutdown-console";

    # bootvine silences the kernel console once it starts, but messages from
    # before that still reach the screen: keep those to errors.
    boot.consoleLogLevel = 3;
  };
}
