# Penpot: self-hosted design and prototyping platform, run as systemd user
# services under an isolated rootless Podman store (so containers stay out of
# both `docker ps` and `podman ps`) with all images fetched and pinned by Nix.
{
  config,
  lib,
  pkgs,
  ...
}: let
  cfg = config.modules.penpot;

  images = {
    frontend = pkgs.dockerTools.pullImage {
      imageName = "penpotapp/frontend";
      imageDigest = "sha256:5b4669098f62e3d4dffc1fb692322bb3a2e9ba2c9c8f314ae093e45841e2306e";
      hash = "sha256-26pE6eGqiksDV0XaodRTOsJcBq2qNGlXVatPrbCSTRw=";
      finalImageName = "penpotapp/frontend";
      finalImageTag = "2.20.0";
      os = "linux";
      arch = "amd64";
    };
    backend = pkgs.dockerTools.pullImage {
      imageName = "penpotapp/backend";
      imageDigest = "sha256:0a851b670861bc58386c352bfa3b951af3b55842510951cb44a2c8019f7e5291";
      hash = "sha256-pmpm7YRxYHBeAAU3VYeKB4eYODdbJtJl9eW6HLgdb2M=";
      finalImageName = "penpotapp/backend";
      finalImageTag = "2.20.0";
      os = "linux";
      arch = "amd64";
    };
    admin-console = pkgs.dockerTools.pullImage {
      imageName = "penpotapp/admin-console";
      imageDigest = "sha256:a63f5abc131274612235360ae94e062cda3f7c9dd2a05c097ebd9cbe18779e39";
      hash = "sha256-PpEzdkLdmFI/rpvOvFxK8aA3Er6o15Ux8VBavRFGX8Y=";
      finalImageName = "penpotapp/admin-console";
      finalImageTag = "2.20.0";
      os = "linux";
      arch = "amd64";
    };
    mcp = pkgs.dockerTools.pullImage {
      imageName = "penpotapp/mcp";
      imageDigest = "sha256:b47fb79fb8db9c2a15a4be6325a758f9d0c0ea6683967c73229266ba37b75f55";
      hash = "sha256-CCF7wIPs3UMUUADzzGj2ahwkffmR3G2mMYLw15jbTis=";
      finalImageName = "penpotapp/mcp";
      finalImageTag = "2.20.0";
      os = "linux";
      arch = "amd64";
    };
    exporter = pkgs.dockerTools.pullImage {
      imageName = "penpotapp/exporter";
      imageDigest = "sha256:0f9594701fbdf085a1c143baf3660ff0c17db864201b4c2a7657651a29a5fe75";
      hash = "sha256-A9HbLkeEMg0W/AIGgRrAilYm44vjpKw+jitjKnhkwzc=";
      finalImageName = "penpotapp/exporter";
      finalImageTag = "2.20.0";
      os = "linux";
      arch = "amd64";
    };
    postgres = pkgs.dockerTools.pullImage {
      imageName = "postgres";
      imageDigest = "sha256:dc4093953f104054d485ef4829eb20b7e72d7aec8851de75408333d4002f9dcd";
      hash = "sha256-svblauXRq34z2sItSfeAf0HdKLoKDIfNgWDdEEQyCpE=";
      finalImageName = "postgres";
      finalImageTag = "15";
      os = "linux";
      arch = "amd64";
    };
    valkey = pkgs.dockerTools.pullImage {
      imageName = "valkey/valkey";
      imageDigest = "sha256:77155c89fcd7fd7a2c129f308630ca0807dc152b913897c7b03e5cfc29197dc0";
      hash = "sha256-1pDd30U4IN0kIjVpACce2Qz833ADRwG1kuOetWxLvqg=";
      finalImageName = "valkey/valkey";
      finalImageTag = "8.1";
      os = "linux";
      arch = "amd64";
    };
    mailpit = pkgs.dockerTools.pullImage {
      imageName = "axllent/mailpit";
      imageDigest = "sha256:1f1a10999bb1ff72519f4d2693b1e08d878dd90f3beeb6abb5ecf1889f960721";
      hash = "sha256-ivzloiYMQqr0PKZpbzfze6tsFn6oS9ozFo/9yAdfZR4=";
      finalImageName = "axllent/mailpit";
      finalImageTag = "v1";
      os = "linux";
      arch = "amd64";
    };
  };

  # Isolated root/runroot so Penpot's containers never appear in `docker ps` or
  # the default `podman ps`. `/run/wrappers/bin` gives rootless Podman its
  # setuid newuidmap/newgidmap helpers inside systemd user units.
  podman = pkgs.writeShellScript "penpot-podman" ''
    set -eu
    export PATH="/run/wrappers/bin:$PATH"
    data_dir="''${XDG_DATA_HOME:-$HOME/.local/share}/penpot/containers"
    run_dir="''${XDG_RUNTIME_DIR}/penpot/containers"
    ${pkgs.coreutils}/bin/mkdir -p "$data_dir" "$run_dir"
    exec ${pkgs.podman}/bin/podman --root "$data_dir" --runroot "$run_dir" "$@"
  '';

  initScript = pkgs.writeShellScript "penpot-init" ''
    set -eu
    state_dir="''${XDG_STATE_HOME:-$HOME/.local/state}/penpot"
    ${pkgs.coreutils}/bin/mkdir -p "$state_dir"

    secret_file="$state_dir/secret.env"
    if [ ! -f "$secret_file" ]; then
      umask 077
      key="$(${pkgs.openssl}/bin/openssl rand -base64 64 | ${pkgs.coreutils}/bin/tr -d '\n')"
      printf 'PENPOT_SECRET_KEY=%s\n' "$key" > "$secret_file"
    fi

    ${podman} network exists penpot || ${podman} network create penpot >/dev/null
    ${podman} volume exists penpot_postgres_v15 || ${podman} volume create penpot_postgres_v15 >/dev/null
    ${podman} volume exists penpot_assets || ${podman} volume create penpot_assets >/dev/null

    load_image() {
      name="$1"
      tarball="$2"
      ref="localhost/penpot/$name:current"
      stamp="$state_dir/image-$name"
      if [ ! -f "$stamp" ] || [ "$(${pkgs.coreutils}/bin/cat "$stamp")" != "$tarball" ] || ! ${podman} image exists "$ref"; then
        loaded="$(${podman} load -q -i "$tarball" | ${pkgs.gnused}/bin/sed -n 's/^Loaded image: //p' | ${pkgs.coreutils}/bin/head -n1)"
        if [ -n "$loaded" ] && [ "$loaded" != "$ref" ]; then
          ${podman} tag "$loaded" "$ref"
        fi
        printf '%s\n' "$tarball" > "$stamp"
      fi
    }

    ${lib.concatStringsSep "\n" (lib.mapAttrsToList (name: img: ''
        load_image ${lib.escapeShellArg name} ${lib.escapeShellArg "${img}"}
      '')
      images)}
  '';

  isHttps = lib.hasPrefix "https://" cfg.publicUri;
  commonFlags = {
    PENPOT_FLAGS = lib.concatStringsSep " " (
      [
        "disable-email-verification"
        "enable-smtp"
        "enable-prepl-server"
        "enable-mcp"
      ]
      ++ lib.optional (!isHttps) "disable-secure-session-cookies"
    );
  };
  commonUri = {
    PENPOT_PUBLIC_URI = cfg.publicUri;
  };
  commonBodySize = {
    PENPOT_HTTP_SERVER_MAX_BODY_SIZE = "367001600";
    PENPOT_HTTP_SERVER_MAX_MULTIPART_BODY_SIZE = "367001600";
  };
  commonDatabase = {
    PENPOT_DATABASE_URI = "postgresql://penpot-postgres/penpot";
    PENPOT_DATABASE_USERNAME = "penpot";
    PENPOT_DATABASE_PASSWORD = "penpot";
  };

  mkContainer = {
    name,
    image,
    env ? {},
    useSecret ? false,
    ports ? [],
    volumes ? [],
    extraArgs ? [],
    after ? [],
    requires ? [],
    postStart ? null,
  }: let
    envArgs = lib.concatMap (k: ["-e" "${k}=${env.${k}}"]) (builtins.attrNames env);
    portArgs = lib.concatMap (p: ["-p" p]) ports;
    volumeArgs = lib.concatMap (v: ["-v" v]) volumes;
    startScript = pkgs.writeShellScript "penpot-run-${name}" ''
      set -eu
      state_dir="''${XDG_STATE_HOME:-$HOME/.local/state}/penpot"
      exec ${podman} run \
        --rm \
        --replace \
        --pull=never \
        --sdnotify=conmon \
        --cgroups=no-conmon \
        --name ${lib.escapeShellArg "penpot-${name}"} \
        --network penpot \
        ${lib.optionalString useSecret ''--env-file "$state_dir/secret.env"''} \
        ${lib.escapeShellArgs (portArgs ++ volumeArgs ++ envArgs ++ extraArgs)} \
        ${lib.escapeShellArg "localhost/penpot/${image}:current"}
    '';
  in {
    Unit = {
      Description = "Penpot (${name})";
      PartOf = ["penpot.target"];
      After = ["penpot-init.service"] ++ after;
      Requires = ["penpot-init.service"] ++ requires;
    };
    Service =
      {
        Type = "notify";
        NotifyAccess = "all";
        ExecStart = "${startScript}";
        ExecStop = "${podman} stop --ignore -t 30 penpot-${name}";
        Restart = "on-failure";
        RestartSec = 5;
        TimeoutStopSec = 45;
      }
      // lib.optionalAttrs (postStart != null) {
        ExecStartPost = "${postStart}";
      };
    Install.WantedBy = ["penpot.target"];
  };

  waitPostgres = pkgs.writeShellScript "penpot-wait-postgres" ''
    set -eu
    for _ in $(${pkgs.coreutils}/bin/seq 1 30); do
      if ${podman} exec penpot-postgres pg_isready -U penpot >/dev/null 2>&1; then
        exit 0
      fi
      ${pkgs.coreutils}/bin/sleep 1
    done
    exit 1
  '';

  waitValkey = pkgs.writeShellScript "penpot-wait-valkey" ''
    set -eu
    for _ in $(${pkgs.coreutils}/bin/seq 1 30); do
      if [ "$(${podman} exec penpot-valkey valkey-cli ping 2>/dev/null || true)" = "PONG" ]; then
        exit 0
      fi
      ${pkgs.coreutils}/bin/sleep 1
    done
    exit 1
  '';
in {
  options.modules.penpot = {
    enable = lib.mkEnableOption "Penpot self-hosted design tool";

    publicUri = lib.mkOption {
      type = lib.types.str;
      default = "https://penpot.localhost";
      description = "Public URI where Penpot is accessed.";
    };

    port = lib.mkOption {
      type = lib.types.port;
      default = 9001;
      description = "Localhost port to bind the Penpot frontend container on.";
    };

    mailpitPort = lib.mkOption {
      type = lib.types.port;
      default = 8025;
      description = "Localhost port to expose Mailpit's web UI on.";
    };
  };

  config = lib.mkIf cfg.enable {
    xdg.configFile."containers/policy.json".text = builtins.toJSON {
      default = [{type = "insecureAcceptAnything";}];
    };

    systemd.user.targets.penpot = {
      Unit.Description = "Penpot design and prototyping platform";
      Install.WantedBy = ["default.target"];
    };

    systemd.user.services = {
      penpot-init = {
        Unit = {
          Description = "Penpot: load Nix-fetched images and initialize state";
          PartOf = ["penpot.target"];
        };
        Service = {
          Type = "oneshot";
          RemainAfterExit = true;
          ExecStart = "${initScript}";
        };
        Install.WantedBy = ["penpot.target"];
      };

      penpot-postgres = mkContainer {
        name = "postgres";
        image = "postgres";
        volumes = ["penpot_postgres_v15:/var/lib/postgresql/data"];
        extraArgs = ["--stop-signal=SIGINT"];
        env = {
          POSTGRES_INITDB_ARGS = "--data-checksums";
          POSTGRES_DB = "penpot";
          POSTGRES_USER = "penpot";
          POSTGRES_PASSWORD = "penpot";
        };
        postStart = waitPostgres;
      };

      penpot-valkey = mkContainer {
        name = "valkey";
        image = "valkey";
        env = {
          VALKEY_EXTRA_FLAGS = "--maxmemory 128mb --maxmemory-policy volatile-lfu";
        };
        postStart = waitValkey;
      };

      penpot-mailpit = mkContainer {
        name = "mailpit";
        image = "mailpit";
        ports = ["127.0.0.1:${toString cfg.mailpitPort}:8025"];
      };

      penpot-backend = mkContainer {
        name = "backend";
        image = "backend";
        useSecret = true;
        volumes = ["penpot_assets:/opt/data/assets"];
        after = ["penpot-postgres.service" "penpot-valkey.service" "penpot-mailpit.service"];
        requires = ["penpot-postgres.service" "penpot-valkey.service"];
        env =
          commonFlags
          // commonUri
          // commonBodySize
          // commonDatabase
          // {
            PENPOT_ADMIN_CONSOLE_URI = "http://penpot-admin-console:3000";
            PENPOT_REDIS_URI = "redis://penpot-valkey/0";
            PENPOT_OBJECTS_STORAGE_BACKEND = "fs";
            PENPOT_OBJECTS_STORAGE_FS_DIRECTORY = "/opt/data/assets";
            PENPOT_TELEMETRY_ENABLED = "false";
            PENPOT_SMTP_DEFAULT_FROM = "no-reply@example.com";
            PENPOT_SMTP_DEFAULT_REPLY_TO = "no-reply@example.com";
            PENPOT_SMTP_HOST = "penpot-mailpit";
            PENPOT_SMTP_PORT = "1025";
            PENPOT_SMTP_USERNAME = "";
            PENPOT_SMTP_PASSWORD = "";
            PENPOT_SMTP_TLS = "false";
            PENPOT_SMTP_SSL = "false";
          };
      };

      penpot-admin-console = mkContainer {
        name = "admin-console";
        image = "admin-console";
        useSecret = true;
        after = ["penpot-postgres.service"];
        requires = ["penpot-postgres.service"];
        env =
          commonUri
          // commonDatabase
          // {
            PENPOT_INTERNAL_URI = "http://penpot-frontend:8080";
          };
      };

      penpot-mcp = mkContainer {
        name = "mcp";
        image = "mcp";
      };

      penpot-exporter = mkContainer {
        name = "exporter";
        image = "exporter";
        useSecret = true;
        after = ["penpot-valkey.service"];
        requires = ["penpot-valkey.service"];
        env =
          commonFlags
          // commonUri
          // {
            PENPOT_INTERNAL_URI = "http://penpot-frontend:8080";
            PENPOT_REDIS_URI = "redis://penpot-valkey/0";
          };
      };

      penpot-frontend = mkContainer {
        name = "frontend";
        image = "frontend";
        ports = ["127.0.0.1:${toString cfg.port}:8080"];
        volumes = ["penpot_assets:/opt/data/assets"];
        after = [
          "penpot-backend.service"
          "penpot-admin-console.service"
          "penpot-mcp.service"
          "penpot-exporter.service"
        ];
        requires = ["penpot-backend.service"];
        env =
          commonFlags
          // commonBodySize
          // commonUri
          // {
            PENPOT_ADMIN_CONSOLE_URI = "http://penpot-admin-console:3000";
          };
      };
    };
  };
}
