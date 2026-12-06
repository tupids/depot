{
  pkgs,
  rust-workspace,
  targets,
  android,
  web,
  vcam,
  helper,
}: let
  inherit (pkgs) lib;
  inherit (targets) host;

  server = rust-workspace.host.build {package = "tetherd";};

  # The wrapper passes its own config file first, so a later `--config` or a
  # flag overrides it. It has no Android SDK, so it runs no emulators, unless
  # `sdk` or the `android_sdk` setting gives it one: an `androidsdk` from
  # nixpkgs' androidenv with the emulator and a system image.
  default = lib.makeOverridable (
    {sdk ? null}:
      pkgs.runCommand "tetherd"
      {
        nativeBuildInputs = [pkgs.makeWrapper];
        meta.mainProgram = "tetherd";
      }
      ''
        makeWrapper ${server}/bin/tetherd $out/bin/tetherd \
          --add-flags "--config ${
          android.defaults sdk (
            {
              web = "${web}";
              android_helper = "${helper}";
            }
            // lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {vcam = "${vcam}/lib/libvcam.so";}
          )
        }" \
          ${
          # setsid keeps an emulator's X server out of tetherd's process group.
          lib.optionalString pkgs.stdenv.hostPlatform.isLinux
          "--prefix PATH : ${lib.makeBinPath [pkgs.util-linux]}"
        }
      ''
  ) {};
in {
  packages = {
    inherit default server;
    # tetherd as dev runs it, with dev's SDK, so its emulators work:
    # `nix run .#tetherd -- <port>`.
    tetherd = default.override {inherit (android) sdk;};
  };

  checks = {inherit server;};

  dev = {
    step,
    built,
    out,
    completed,
    ports,
    defaults,
    ...
  }: let
    linux = pkgs.stdenv.hostPlatform.isLinux;
    binary = "${out "server"}/tetherd";
  in
    built "server" {
      command = host.build "tetherd";
      from = "${host.output}/tetherd";
      to = binary;
      sources = rust-workspace.watched "tetherd";
    }
    // {
      # systemfd holds the listening socket across restarts, so the page's
      # requests wait instead of being refused. --no-pid because tetherd is not
      # systemfd's own child. watchexec restarts tetherd inside systemfd,
      # because process-compose's own watch would drop the socket. The stop
      # timeout leaves room for the emulators to save their snapshots. The shim
      # is passed by full path because the emulators load it through LD_PRELOAD.
      server = {
        command = step "server" ''
          mkdir -p .cache
          touch .cache/config.toml
          exec systemfd --no-pid --socket "http::127.0.0.1:${ports.server}" -- \
            watchexec --restart --no-vcs-ignore --debounce 500ms --watch "${binary}" \
            --stop-signal SIGTERM --stop-timeout 70s \
            -- "exec ${binary} --config ${defaults} --config .cache/config.toml \
            --android-helper ${out "android-helper"}/helper.dex \
            ${lib.optionalString linux "--vcam ${out "vcam"}/libvcam.so"} \
            --origin localhost:${ports.tether} --origin 127.0.0.1:${ports.tether} ${ports.server}"
        '';

        depends_on =
          {
            server-build = completed;
            android-helper-build = completed;
          }
          // lib.optionalAttrs linux {vcam-build = completed;};
      };
    };
}
