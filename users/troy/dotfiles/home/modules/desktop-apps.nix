# Desktop-agnostic GUI apps and defaults, used by the cosmic-desktop module.
{
  config,
  lib,
  pkgs,
  osConfig,
  ...
}: let
  cfg = config.modules.desktop-apps;
  # Its desktop file's name: chromium installs chromium-browser.desktop.
  browser = "chromium-browser";
  # Kept (they still open their files) but out of the app grid and the
  # launcher: Cabin covers screenshots and night light, and the rest are
  # config tools or viewers only opened through a file.
  hiddenApps = with pkgs; {
    "qt5ct" = libsForQt5.qt5ct;
    "qt6ct" = kdePackages.qt6ct;
    "cups" = cups;
    "io.github.cosmic_nightlight.settings" = osConfig.programs.cosmic-nightlight.package;
    "com.system76.CosmicScreenshot" = cosmic-screenshot;
    "com.system76.CosmicPlayer" = cosmic-player;
    "com.system76.CosmicViewer" = cosmic-viewer;
    "com.system76.CosmicReader" = cosmic-reader;
  };
in {
  options.modules.desktop-apps = {
    enable = lib.mkEnableOption "desktop applications";

    extraPackages = lib.mkOption {
      type = lib.types.listOf lib.types.package;
      default = [];
      description = "Additional desktop packages";
    };
  };

  config = lib.mkIf cfg.enable {
    home.packages = with pkgs;
      [
        (chromium.override {
          commandLineArgs = "--force-dark-mode";
          enableWideVine = true;
        })
        vscode
        vesktop
        pdfcraft
        # Sony's push server leaves out its intermediate cert, so chiaki-ng
        # rebuilds the chain from the CA bundle libcurl reports. nixpkgs curl
        # reports none (it only falls back to OpenSSL's), so PSN remote play
        # failed; give its curl the NixOS bundle path.
        #
        # nixpkgs now wraps nanopb_generator.py in a bash script, and
        # chiaki-ng's lib/protobuf/CMakeLists.txt passes it to python as a
        # file. Run the wrapper directly.
        ((chiaki-ng.override {
            curlFull = curlFull.overrideAttrs (old: {
              configureFlags = old.configureFlags ++ ["--with-ca-bundle=/etc/ssl/certs/ca-certificates.crt"];
            });
          }).overrideAttrs (old: {
            postPatch =
              (old.postPatch or "")
              + ''
                substituteInPlace lib/protobuf/CMakeLists.txt \
                  --replace-fail '"''${PYTHON_EXECUTABLE}" "''${NANOPB_GENERATOR_PY}"' '"''${NANOPB_GENERATOR_PY}"'
              '';
          }))
        # OBS lists NVENC only if its probe, bin/obs-nvenc-test, succeeds. nixpkgs
        # gives only lib/ the driver runpath, so the probe can't load
        # libnvidia-encode; and it gives up after 2.5s, less than the dGPU takes
        # to wake from D3cold.
        (obs-studio.overrideAttrs (old: {
          postPatch =
            (old.postPatch or "")
            + ''
              substituteInPlace plugins/obs-nvenc/obs-nvenc-test/obs-nvenc-test.cpp \
                --replace-fail 'wait_for(2.5s)' 'wait_for(10s)'
            '';
          postFixup =
            old.postFixup
            + ''
              addDriverRunpath $out/bin/.obs-nvenc-test-wrapped
            '';
        }))
      ]
      ++ cfg.extraPackages;

    services.gnome-keyring = {
      enable = true;
      components = ["pkcs11" "secrets" "ssh"];
    };

    xdg.mimeApps = {
      enable = true;
      defaultApplications =
        {
          "text/html" = "${browser}.desktop";
          "x-scheme-handler/http" = "${browser}.desktop";
          "x-scheme-handler/https" = "${browser}.desktop";
          "x-scheme-handler/terminal" = "com.mitchellh.ghostty.desktop";
          "application/pdf" = "ai.storyteller.pdfcraft.desktop";
        }
        # Text and code in VS Code: xdg-open doesn't fall back from a kind
        # of text (Markdown, JSON…) to plain text's app, so each is named.
        // lib.genAttrs [
          "text/plain"
          "text/markdown"
          "application/json"
          "text/x-python"
          "text/x-shellscript"
          "application/x-shellscript"
          "text/csv"
          "text/tab-separated-values"
          "text/x-csrc"
          "text/x-chdr"
          "text/x-c++src"
          "text/x-c++hdr"
          "text/rust"
          "text/javascript"
          "application/yaml"
          "application/toml"
          "text/x-nix"
          "application/xml"
          "text/xml"
          "text/x-go"
          "text/x-java"
          "text/x-log"
          "text/css"
          "text/x-scss"
          "application/sql"
          "text/x-lua"
          "application/x-ruby"
          "text/x-patch"
          "text/x-kotlin"
          "text/x-haskell"
        ] (_: "code.desktop");
    };
    xdg.configFile."mimeapps.list".force = true;

    # Ghostty's own icon is a terminal window; use Papirus's plain blue ghost instead,
    # installed under its own name so any icon theme falls through to it.
    # A copy of each hidden app's entry with NoDisplay=true over the
    # package's own: not Hidden=true, which would count it uninstalled and
    # leave its files with nothing to open them.
    xdg.dataFile =
      lib.mapAttrs' (id: pkg:
        lib.nameValuePair "applications/${id}.desktop" {
          source = pkgs.runCommand "${id}-hidden.desktop" {} ''
            sed -e '/^NoDisplay=/d' -e '/^\[Desktop Entry\]/a NoDisplay=true' \
              ${pkg}/share/applications/${id}.desktop > $out
          '';
          force = true;
        })
      hiddenApps
      // {
        "icons/hicolor/scalable/apps/ghostty-ghost.svg" = {
          source = "${pkgs.papirus-icon-theme}/share/icons/Papirus/64x64/apps/com.mitchellh.ghostty.svg";
          force = true;
        };
        "applications/com.mitchellh.ghostty.desktop" = {
          source = pkgs.runCommand "ghostty-ghost.desktop" {} ''
            # `+new-window`, not `--gtk-single-instance=true`: it asks the running
            # Ghostty for a window and sends the directory it was started in, so
            # the file explorer's "Open in Terminal" (which runs this in the folder)
            # opens there; single-instance dropped the directory and opened in ~.
            sed -e "s|^Icon=.*|Icon=ghostty-ghost|" \
                -e "s|^Exec=ghostty .*|Exec=ghostty +new-window|" \
              ${pkgs.ghostty}/share/applications/com.mitchellh.ghostty.desktop > $out
          '';
          force = true;
        };
      };
  };
}
