# Loopback-only Caddy reverse proxy for local `https://<name>.localhost`
# services, backed by a `.localhost`-only Name-Constrained Root CA trusted via
# native `security.pki.certificateFiles` and `~/.pki/nssdb`. Caddy manages the
# intermediate and 30-day per-site leaf lifecycles.
{
  config,
  lib,
  pkgs,
  ...
}: let
  cfg = config.modules.caddy;

  # Clear Caddy's cached local intermediate/leaf certs whenever the root cert
  # changes so Caddy immediately mints fresh ones chained to the current root.
  syncRootScript = pkgs.writeShellScript "caddy-sync-root" ''
    set -eu
    caddy_pki="/var/lib/caddy/.local/share/caddy"
    stamp="$caddy_pki/root-cert-path"
    if [ ! -f "$stamp" ] || [ "$(${pkgs.coreutils}/bin/cat "$stamp")" != "${cfg.caCertFile}" ]; then
      ${pkgs.coreutils}/bin/rm -rf "$caddy_pki/pki/authorities/local" "$caddy_pki/certificates/local"
      ${pkgs.coreutils}/bin/mkdir -p "$caddy_pki"
      printf '%s\n' "${cfg.caCertFile}" > "$stamp"
    fi
  '';

  trustCaScript = pkgs.writeShellScript "caddy-trust-ca" ''
    set -eu
    nssdb="$HOME/.pki/nssdb"
    if [ -d "$nssdb" ]; then
      ${pkgs.nssTools}/bin/certutil -d "sql:$nssdb" -D -n "Caddy Local Authority" 2>/dev/null || true
      ${pkgs.nssTools}/bin/certutil -d "sql:$nssdb" -D -n "Localhost Development Root CA" 2>/dev/null || true
      ${pkgs.nssTools}/bin/certutil -d "sql:$nssdb" -A -t "C,," -n "Localhost Development Root CA" -i "${cfg.caCertFile}"
    fi
  '';
in {
  options.modules.caddy = {
    enable = lib.mkEnableOption "loopback Caddy reverse proxy for local services";

    sites = lib.mkOption {
      type = lib.types.attrsOf lib.types.port;
      default = {};
      example = {penpot = 9001;};
      description = "Map of `<name>.localhost` subdomains to local upstream ports.";
    };

    caCertFile = lib.mkOption {
      type = lib.types.path;
      description = "Public `.localhost`-constrained Root CA certificate.";
    };

    caKeyFile = lib.mkOption {
      type = lib.types.str;
      description = "Runtime path to the Root CA private key (e.g. from sops-nix).";
    };
  };

  config = lib.mkIf cfg.enable {
    security.pki.certificateFiles = [cfg.caCertFile];

    # Node.js compiles its own CA store instead of reading /etc/ssl/certs.
    environment.sessionVariables.NODE_EXTRA_CA_CERTS = "${cfg.caCertFile}";

    services.caddy = {
      enable = true;
      globalConfig = ''
        default_bind 127.0.0.1 ::1
        pki {
          ca local {
            root {
              cert ${cfg.caCertFile}
              key ${cfg.caKeyFile}
            }
          }
        }
      '';
      virtualHosts = lib.mapAttrs' (name: port:
        lib.nameValuePair "${name}.localhost" {
          extraConfig = ''
            tls {
              issuer internal {
                lifetime 30d
              }
            }
            reverse_proxy 127.0.0.1:${toString port}
          '';
        })
      cfg.sites;
    };

    systemd.services.caddy.serviceConfig.ExecStartPre = ["${syncRootScript}"];

    systemd.user.services.caddy-trust-ca = {
      description = "Trust .localhost Root CA in browser NSS store";
      wantedBy = ["default.target"];
      serviceConfig = {
        Type = "oneshot";
        RemainAfterExit = true;
        ExecStart = "${trustCaScript}";
      };
    };
  };
}
