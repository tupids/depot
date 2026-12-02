# The SDK is unfree and has a licence to accept. nixpkgs builds it only for a
# `pkgs` whose config does both, which default.nix's caller or nix/dev/pkgs.nix decides.
{pkgs}: rec {
  compose = extra:
    (pkgs.androidenv.composeAndroidPackages (
      {
        includeEmulator = true;
        cmdLineToolsVersion = "8.0";
        platformVersions = ["36"];
      }
      // extra
    )).androidsdk;

  # android.jar and R8 for the helper. It has no system image, which is most
  # of an SDK's size, and no emulator.
  tools = compose {includeEmulator = false;};

  # The SDK dev's tetherd runs emulators from. The packaged tetherd has none
  # unless it is given one (crates/server/package.nix). The image is for the
  # host's architecture, because emulating another one is too slow to use.
  sdk = compose {
    includeSystemImages = true;
    systemImageTypes = ["google_apis"];
    abiVersions = [
      (
        if pkgs.stdenv.hostPlatform.isAarch64
        then "arm64-v8a"
        else "x86_64"
      )
    ];
  };

  # tetherd's build.rs (crates/server/build.rs) generates a gRPC client from
  # emulator_controller.proto in this folder. It is fetched alone, because
  # taking it from an SDK evaluates thousands of androidenv derivations. It is
  # from emu-36-1-release, the newest release AOSP publishes, which has the
  # screenshot stream crates/server/src/boot.rs uses. googlesource serves a
  # file only as base64.
  protos = {
    EMULATOR_PROTOS = pkgs.runCommand "emulator-protos" {} ''
      mkdir $out
      base64 -d ${pkgs.fetchurl {
        url = "https://android.googlesource.com/platform/external/qemu/+/9f0811e72acfc46edc39d3d0baedd796f7d03309/android/android-grpc/services/emulator-controller/proto/emulator_controller.proto?format=TEXT";
        hash = "sha256-ruFfhB7qF6eK8ip0OQcjiTzcIAttfDeu2/nqYvU3PxA=";
      }} > $out/emulator_controller.proto
    '';
  };

  # crates/android/src/scrcpy.rs speaks this version's protocol.
  scrcpyVersion = "5.0.1";
  scrcpyServer = pkgs.fetchurl {
    url = "https://github.com/Genymobile/scrcpy/releases/download/v${scrcpyVersion}/scrcpy-server-v${scrcpyVersion}";
    hash = "sha256-dk6295gR1SEf6d80ESCIK6mZTHphuJfXvz+2YuU7xTY=";
  };

  defaults = sdk: extra:
    (pkgs.formats.toml {}).generate "tetherd.toml" (
      pkgs.lib.optionalAttrs (sdk != null) {android_sdk = "${sdk}";}
      // {
        scrcpy_server = "${scrcpyServer}";
        ffmpeg = pkgs.lib.getExe pkgs.ffmpeg-headless;
      }
      // pkgs.lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {
        xwayland_satellite = pkgs.lib.getExe pkgs.xwayland-satellite;
      }
      // extra
    );
}
