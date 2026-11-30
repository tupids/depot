{
  config,
  lib,
  pkgs,
  ...
}: let
  cfg = config.modules.fish;
in {
  options.modules.fish = {
    enable = lib.mkEnableOption "Fish shell";
  };

  config = lib.mkIf cfg.enable {
    # Wraps `nix-shell` and `nix develop` so they drop into fish, not bash,
    # with build output piped through nix-output-monitor (also installs `nom`).
    programs.nix-your-shell = {
      enable = true;
      nix-output-monitor.enable = true;
    };

    programs.fish = {
      enable = true;

      # mkAfter so the `nix` function from nix-your-shell exists before it is wrapped.
      interactiveShellInit = lib.mkAfter ''
        set fish_greeting
        export SHELL="${pkgs.fish}/bin/fish"
        devenv hook fish | source

        # nom only has build, shell and develop subcommands, so nix-your-shell
        # leaves `nix flake check` alone. Its JSON log goes to `nom --json` here.
        functions --copy nix __nix_your_shell
        function nix --wraps nix
            if test "$argv[1]" = flake -a "$argv[2]" = check
                command nix $argv --log-format internal-json &| nom --json
                return $pipestatus[1]
            end

            __nix_your_shell $argv
        end
      '';

      shellAliases = {
        gp = "git push";
        gs = "git status";
        gd = "git diff";
        gl = "git lg";
        # nix-your-shell covers `nix build/shell/develop` and `nix-shell`.
        nix-build = "nom-build";
        vim = "nvim";
        vi = "nvim";
        ls = "eza";
        cat = "bat";
        ".." = "cd ..";
        "..." = "cd ../..";
        "...." = "cd ../../..";
      };

      functions = {
        gcl = "git clone $argv[1] && cd (basename $argv[1] .git)";
        mkcd = "mkdir -p $argv[1] && cd $argv[1]";
      };
    };

    # Auto-launch Fish from Bash
    programs.bash = {
      enable = true;
      initExtra = ''
        if [[ -z $IN_NIX_SHELL && $(${pkgs.procps}/bin/ps --no-header --pid=$PPID --format=comm) != "fish" && -z ''${BASH_EXECUTION_STRING} ]]; then
          shopt -q login_shell && LOGIN_OPTION='--login' || LOGIN_OPTION=""
          exec ${pkgs.fish}/bin/fish $LOGIN_OPTION
        fi
      '';
    };
  };
}
