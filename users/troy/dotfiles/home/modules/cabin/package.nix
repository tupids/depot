# Cabin: Troy's panels for COSMIC, one fixed layout, built from the crate
# next to this file. cabind draws the panels; cabin-applet is the buttons
# on the panel; cabinctl drives them from a shell.
# Cargo.nix is generated: rerun cargo-nix's generator after changing
# Cargo.toml or Cargo.lock, or adding a binary.
{
  lib,
  pkgs,
  stdenv,
  cargo-nix,
  rust,
  libcosmicAppHook,
  pkg-config,
  pipewire,
  wireplumber,
  pulseaudio,
  curl,
  pciutils,
  ffmpeg,
  wl-clipboard,
  libqalculate,
  fd,
  cantarell-fonts,
  papirus-icon-theme,
  fetchFromGitHub,
  libgbm,
  libGL,
  libxkbcommon,
  libx11,
  libxcursor,
  libxi,
  libxcb,
  wayland,
  vulkan-loader,
  zstd,
  sqlite,
  fetchzip,
}: let
  # Tabler Icons, the outline set, embedded by name at build time.
  tabler-icons = fetchFromGitHub {
    owner = "tabler";
    repo = "tabler-icons";
    rev = "v3.51.0";
    hash = "sha256-DouIBFdzy/ENlzSCiMkn1iYakO6i66IvKEuTwm4vWRQ=";
  };
  # The file explorer's file icons: vscode-icons (the pack Troy's editor
  # shows), its release archive: the SVGs and its map of names to them.
  vscode-icons = fetchzip {
    url = "https://github.com/vscode-icons/vscode-icons/releases/download/v13.0.0/vscode-icons-13.0.0.vsix";
    extension = "zip";
    stripRoot = false;
    hash = "sha256-kf6uq3u1t4y+v6HL/UnXZg0bNs/UGLJPj95WzPxJmiY=";
  };

  cargo = cargo-nix.lib.fromCargoLock {
    src = ./.;
    cargoNix = ./Cargo.nix;
    toolchain = {
      inherit pkgs;
      # The official Rust binaries, same version as nixpkgs' rustc: that one
      # is built from source against a shared libLLVM and took 2m31s to build
      # this crate, against 1m41s with these.
      rustc = rust.packages.prebuilt.rustc;
      # Link through Nix's cc wrapper, not the bundled rust-lld: the wrapper
      # is what puts the libraries' store paths in RUNPATH.
      host.rustflags = ["-C" "linker-features=-lld"];
    };
    crates = {
      cabin = {
        default = {
          env.TABLER_ICONS_DIR = "${tabler-icons}/icons/outline";
          # gbm for the live window pictures' GPU buffers. The rest are
          # dlopen()ed by libcosmic and iced, so they are linked by hand as
          # libcosmicAppHook does through cargo's RUSTFLAGS, which cargo-nix
          # does not read.
          buildInputs = [libgbm libGL libxkbcommon libx11 libxcursor libxi libxcb wayland vulkan-loader];
          rustflags =
            ["-C" "link-arg=-Wl,--push-state,--no-as-needed"]
            ++ lib.concatMap (name: ["-C" "link-arg=-l${name}"]) [
              "EGL"
              "xkbcommon"
              "X11"
              "X11-xcb"
              "Xcursor"
              "Xi"
              "xcb"
              "wayland-client"
              "wayland-egl"
              "vulkan"
            ]
            ++ ["-C" "link-arg=-Wl,--pop-state"];
        };
        # include_str! and include_bytes! of data/web-shortcuts.ron and data/icons.
        lib.src = ./data;
      };
      # Link the system's zstd and SQLite, not the copies their build scripts
      # build in the dev loop.
      zstd-sys.buildScript.run = {
        nativeBuildInputs = [pkg-config];
        buildInputs = [zstd];
        env.ZSTD_SYS_USE_PKG_CONFIG = "1";
      };
      libsqlite3-sys.buildScript.run = {
        nativeBuildInputs = [pkg-config];
        buildInputs = [sqlite];
        env.LIBSQLITE3_SYS_USE_PKG_CONFIG = "1";
      };

      smithay-client-toolkit.buildScript.run = {
        nativeBuildInputs = [pkg-config];
        buildInputs = [libxkbcommon];
      };
    };
  };
in
  # cargo-nix's result is a plain runCommand, so the wrapping and the files
  # below go in a derivation of their own that copies its binaries.
  stdenv.mkDerivation {
    pname = "cabin";
    version = "0.1.0";

    src = lib.fileset.toSource {
      root = ./.;
      fileset = ./data;
    };

    strictDeps = true;
    nativeBuildInputs = [libcosmicAppHook];

    dontConfigure = true;
    dontBuild = true;

    installPhase = ''
      runHook preInstall
      mkdir -p $out
      cp -rL ${cargo.build {package = "cabin";}}/bin $out/bin
      chmod -R u+w $out/bin
      runHook postInstall
    '';

    # It shells out to these for sound and cover art, and cabin-capture to
    # ffmpeg (recordings, with PulseAudio for their sound; the headless one
    # has none), pw-cli/pw-link (an app's sound) and wl-copy (screenshots,
    # and a sum's answer); the search to qalc (sums) and fd (`find`, and the
    # file explorer's search).
    preFixup = ''
      libcosmicAppWrapperArgs+=(--prefix PATH : ${lib.makeBinPath [pipewire wireplumber pulseaudio curl pciutils ffmpeg wl-clipboard libqalculate fd]})
      libcosmicAppWrapperArgs+=(--set QS_FONT_DIR ${cantarell-fonts}/share/fonts)
      # The overview's web searches show their engine's icon from here.
      libcosmicAppWrapperArgs+=(--set CABIN_WEB_ICONS ${papirus-icon-theme}/share/icons/Papirus/64x64/apps)
      libcosmicAppWrapperArgs+=(--set CABIN_FILE_ICONS ${vscode-icons}/extension)
    '';

    postInstall = ''
      mkdir -p $out/share/applications $out/share/dbus-1/services
      for id in dev.troy.Cabin dev.troy.Cabin.Clock dev.troy.Cabin.System dev.troy.Cabin.Workspaces; do
        sed "s|@bindir@|$out/bin|" data/$id.desktop.in > $out/share/applications/$id.desktop
      done
      # Started on the first call if the session hasn't started it yet.
      sed "s|@bindir@|$out/bin|" data/dev.troy.Cabin.service.in > $out/share/dbus-1/services/dev.troy.Cabin.service
      # The file explorer: its window, and the three names its one process
      # answers to (its own, "show in folder", and the Open/Save portal).
      sed "s|@bindir@|$out/bin|" data/dev.troy.Cabin.Files.desktop.in > $out/share/applications/dev.troy.Cabin.Files.desktop
      for name in dev.troy.Cabin.Files org.freedesktop.FileManager1 org.freedesktop.impl.portal.desktop.cabin; do
        sed -e "s|@bindir@|$out/bin|" -e "s|@name@|$name|" data/cabin-files.service.in > $out/share/dbus-1/services/$name.service
      done
      install -Dm644 data/cabin.portal $out/share/xdg-desktop-portal/portals/cabin.portal
      id=dev.troy.Cabin
      install -Dm644 data/$id.svg $out/share/icons/hicolor/scalable/apps/$id.svg
    '';

    meta = {
      description = "Troy's panels for COSMIC: quick settings, date menu, System monitor";
      license = lib.licenses.gpl3Only;
      mainProgram = "cabind";
    };
  }
