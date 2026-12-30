{
  atk,
  bun,
  cacert,
  cairo,
  cargo-tauri,
  dbus,
  fetchFromGitHub,
  fetchurl,
  gdk-pixbuf,
  glib,
  gst_all_1,
  gtk3,
  lib,
  libayatana-appindicator,
  librsvg,
  libsoup_3,
  makeWrapper,
  nodejs,
  openssl,
  pango,
  pkg-config,
  pkgs,
  python3,
  rust-overlay,
  rustPlatform,
  stdenv,
  stdenvNoCC,
  webkitgtk_4_1,
  wrapGAppsHook4,
}: let
  version = "0.19.0";

  src = fetchFromGitHub {
    owner = "open-pencil";
    repo = "open-pencil";
    tag = "v${version}";
    hash = "sha256-EMviVM51Y3eJEnWKKup+HONPxKVfsP/0UUJ0D8dVqV4=";
  };

  fetchForkRelease = {
    repo,
    tag,
    files,
  }:
    lib.mapAttrs (name: sha256:
      fetchurl {
        url = "https://github.com/${repo}/releases/download/${tag}/${name}";
        inherit sha256;
      })
    files;

  canvaskitFiles = fetchForkRelease {
    repo = "open-pencil/skia";
    tag = "canvaskit-8d0c6844f82f768723b4387ed1f32d364be67fea";
    files = {
      "canvaskit.js" = "724ff2c4c894c7a83b459dc55f6d38259b09b95e7e08c5b7c473fece3bf3eb40";
      "canvaskit.wasm" = "d60f0ca475c4cf488782d696a78ffcd1741d79487ba70b8249bea1521493b0c2";
      "index.d.ts" = "dc1d6615689fe513d58ce011759cc1c00a69b93eb7e5c21a0e244fe46e1e270c";
      "THIRD-PARTY-NOTICES.md" = "885ec03e9feafe74d061056775fee670a8859389317fa60ee91d6bb678822128";
    };
  };

  taffyFiles = fetchForkRelease {
    repo = "open-pencil/taffy";
    tag = "taffy-15f262bc037c8d91ec6b6cebdb1a736e65d68389";
    files = {
      "taffy.js" = "0a49d76c6796901fda2de4b77f23a4fbd5d0adaa9549c7721fc62e0da9278d8f";
      "taffy.wasm" = "dc3fdc9c9694529637214324ae8448cdafb0d1473314642fd1e54711df5b552b";
      "taffy.d.ts" = "fe4a51ea45ceb670d4dc2a60d0c569b363581808237f61bf5e5cd3fceedbe970";
      "THIRD-PARTY-NOTICES.md" = "4a95dc03ae598a0e104b57e8164385f08944e479e52c239fb1c54c8053997ae5";
    };
  };

  bunCache = stdenvNoCC.mkDerivation {
    name = "openpencil-bun-cache-${version}";
    inherit src;
    nativeBuildInputs = [bun cacert];

    outputHashAlgo = "sha256";
    outputHashMode = "recursive";
    outputHash = "sha256-75Fuxb3xDpD5loTges9jVwLu37MXJmI2CV6lkRIRRjs=";

    dontConfigure = true;
    dontFixup = true;

    buildPhase = ''
      export HOME=$TMPDIR
      export BUN_INSTALL_CACHE_DIR=$TMPDIR/bun-cache
      mkdir -p "$BUN_INSTALL_CACHE_DIR"
      bun install --frozen-lockfile --ignore-scripts --no-progress --backend=copyfile
    '';

    installPhase = ''
      mkdir -p "$out"
      cp -r "$TMPDIR/bun-cache/." "$out/"
      rm -rf "$out/.cache"
    '';
  };

  rustToolchain = (pkgs.extend (import rust-overlay)).rust-bin.stable.latest.minimal.override {
    targets = ["wasm32-unknown-unknown"];
  };

  cargoDeps = rustPlatform.fetchCargoVendor {
    inherit src;
    name = "openpencil-${version}-vendor";
    hash = "sha256-ig7LMmAcQzkYgHhnFnhnXE5ZLa6peXjZDB46gYpeY3Y=";
  };
in
  stdenv.mkDerivation {
    pname = "openpencil";
    inherit version src cargoDeps;

    nativeBuildInputs = [
      bun
      cargo-tauri.hook
      makeWrapper
      nodejs
      pkg-config
      python3
      rustPlatform.cargoSetupHook
      rustToolchain
      wrapGAppsHook4
    ];

    buildInputs = [
      atk
      cairo
      dbus
      gdk-pixbuf
      glib
      gst_all_1.gst-plugins-bad
      gst_all_1.gst-plugins-base
      gst_all_1.gst-plugins-good
      gst_all_1.gstreamer
      gtk3
      libayatana-appindicator
      librsvg
      libsoup_3
      openssl
      pango
      webkitgtk_4_1
    ];

    tauriRoot = "desktop";
    tauriBuildFlags = ["--no-bundle"];

    preBuild = ''
      export HOME=$TMPDIR
      export LD_LIBRARY_PATH="${lib.makeLibraryPath [stdenv.cc.cc.lib]}''${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
      export BUN_INSTALL_CACHE_DIR=$TMPDIR/bun-cache
      cp -r ${bunCache} "$BUN_INSTALL_CACHE_DIR"
      chmod -R u+w "$BUN_INSTALL_CACHE_DIR"

      bun install --frozen-lockfile --ignore-scripts --offline --no-progress
      patchShebangs node_modules packages tools

      mkdir -p packages/canvaskit/dist packages/taffy/dist
      ${lib.concatStringsSep "\n" (lib.mapAttrsToList (name: file: "cp ${file} packages/canvaskit/dist/${name}") canvaskitFiles)}
      ${lib.concatStringsSep "\n" (lib.mapAttrsToList (name: file: "cp ${file} packages/taffy/dist/${name}") taffyFiles)}

      bun run generate:icons --target desktop
      bun run generate:tauri-menu
      bun run build:packages
      bunx vite build
    '';

    # Prevent tauri.conf.json's beforeBuildCommand from re-running build/lint.
    postPatch = ''
      substituteInPlace desktop/tauri.conf.json \
        --replace-fail '"beforeBuildCommand": "bun run generate:icons --target desktop && bun run generate:tauri-menu && bun run build"' '"beforeBuildCommand": ""'
    '';

    installPhase = ''
      runHook preInstall

      install -Dm755 target/${stdenv.hostPlatform.rust.rustcTarget}/release/OpenPencil $out/bin/openpencil-desktop
      install -Dm644 desktop/linux/net.dannote.open-pencil.metainfo.xml \
        $out/share/metainfo/net.dannote.open-pencil.metainfo.xml

      install -Dm644 desktop/icons/32x32.png $out/share/icons/hicolor/32x32/apps/OpenPencil.png
      install -Dm644 desktop/icons/128x128.png $out/share/icons/hicolor/128x128/apps/OpenPencil.png
      install -Dm644 desktop/icons/128x128@2x.png $out/share/icons/hicolor/256x256/apps/OpenPencil.png

      mkdir -p $out/share/applications
      cat > $out/share/applications/OpenPencil.desktop << 'EOF'
      [Desktop Entry]
      Categories=Graphics;
      Comment=OpenPencil desktop app
      Exec=openpencil-desktop %U
      StartupWMClass=openpencil-desktop
      Icon=OpenPencil
      Name=OpenPencil
      Terminal=false
      Type=Application
      MimeType=application/x-pencil-pen;application/x-sketch;application/x-figma;application/x-figjam;application/x-figma-slides;application/vnd.jgraph.mxfile;text/vnd.mermaid;x-scheme-handler/openpencil
      EOF

      # Install workspace runtime for CLI and MCP server.
      mkdir -p $out/lib/openpencil
      cp -a package.json node_modules packages $out/lib/openpencil/
      find "$out/lib/openpencil" -xtype l -delete

      makeWrapper ${nodejs}/bin/node $out/bin/openpencil \
        --add-flags "$out/lib/openpencil/packages/cli/bin/openpencil.js"
      makeWrapper ${nodejs}/bin/node $out/bin/openpencil-mcp \
        --add-flags "$out/lib/openpencil/packages/mcp/dist/stdio.mjs"
      makeWrapper ${nodejs}/bin/node $out/bin/openpencil-mcp-http \
        --add-flags "$out/lib/openpencil/packages/mcp/dist/index.mjs"

      runHook postInstall
    '';
  }
