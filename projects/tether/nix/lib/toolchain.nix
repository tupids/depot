# The Rust workspace, built by cargo-nix with one derivation per rustc
# invocation, so that a change rebuilds only what depends on it.
{
  pkgs,
  cargo-nix,
  rust-overlay,
  # tether's own files. Its folder also holds `.modules/` and `.workspace/` in a josh view, and
  # their manifests are not tether's.
  src,
  targets,
  android,
}: let
  inherit (pkgs) lib;
  fs = lib.fileset;

  # rust-toolchain.toml names every component and target that the builds and the dev shell use. The
  # overlay is laid over `pkgs` alone, since `pkgs.extend` would evaluate a second nixpkgs.
  rust = (lib.fix (final: import rust-overlay (pkgs // final) pkgs)).rust-bin.fromRustupToolchainFile ../../rust-toolchain.toml;

  toolchain = {
    inherit pkgs;
    rustc = rust;
    # Its `[build] rustflags` are for dev's cargo, and only web-sys reads
    # them, so `crates` gives the flag to web-sys alone.
    cargoConfig = ../../.cargo/config.toml;
    cargoConfigIgnore = ["build.rustflags"];
    targets.wasm = {
      triple = "wasm32-unknown-unknown";
      env = targets.wasmCompiler;
    };
  };

  # Files members read as they build or test, besides their Rust and
  # manifests. The page's components read their .module.scss as they compile
  # (stylance's `import_style!`).
  extraFiles = {
    web = fs.fileFilter (file: lib.hasSuffix ".module.scss" file.name) ../../crates/web;
    quicktime = ../../crates/quicktime/fixtures;
  };

  crates = {
    web-sys.default.rustflags = ["--cfg=web_sys_unstable_apis"];
    web.bin.web.src = extraFiles.web;
    quicktime.lib.src = extraFiles.quicktime;

    # tetherd's build.rs reads the emulator's protos.
    tetherd.buildScript.run.env = android.protos;
    vcam.buildScript.run.env = targets.bindgen;
    v4l2-sys-mit.buildScript.run.env = targets.bindgen;

    yuv-sys.buildScript.run = {
      env = targets.bindgen;

      # Its build.rs copies libyuv out of its own source and edits the
      # copies, which keep the store's read-only mode.
      overrideAttrs = _: {
        preBuild = ''
          cp -r --no-preserve=mode "$CARGO_MANIFEST_DIR" "$TMPDIR/source"
          export CARGO_MANIFEST_DIR=$TMPDIR/source
        '';
      };
    };
  };

  cargo = cargo-nix.fromCargoLock {
    inherit src;
    cargoNix = ../../Cargo.nix;
    inherit toolchain crates;
  };

  inherit (cargo) data;

  # A member's files, by package name. A member inside another, as the codec
  # is in web, is left out of the outer one.
  crateFiles = name: let
    package = data.packages.${data.members.${name}};
  in
    fs.unions (
      [(fs.fromSource (cargo-nix.cleanRustSource (../.. + "/${package.source.path}")))]
      ++ lib.optional (extraFiles ? ${name}) extraFiles.${name}
    );

  # The folders of a member and the members it depends on. dev-dependencies
  # are left out because only the tests need them.
  foldersOf = name:
    map (item: data.packages.${item.key}.source.path) (
      builtins.genericClosure {
        startSet = [{key = data.members.${name};}];
        operator = item:
          map (dependency: {key = dependency.package;}) (
            lib.filter (
              dependency:
                (dependency.kind or null) != "dev" && data.packages.${dependency.package}.source.type == "path"
            )
            data.packages.${item.key}.dependencies
          );
      }
    );
in {
  inherit rust crateFiles;

  # Points at the rust-src component directly and not through the toolchain,
  # where it is a symlink. nix reads a lockfile from here during evaluation, and
  # pure evaluation does not follow a symlink from one store path into another.
  rustSrc = "${rust.passthru.availableComponents.rust-src}/lib/rustlib/src/rust/library";

  llvmTools = "${rust}/lib/rustlib/${pkgs.stdenv.hostPlatform.rust.rustcTarget}/bin";

  # The workspace for this machine, and for the browser with Cargo.toml's
  # web-release profile.
  host = cargo;
  wasm = (cargo.extend {profile = "web-release";}).toolchain.wasm;

  # The paths a dev build of one member reads (nix/dev/helpers.nix): the member, the members it
  # depends on, and the files every cargo build reads.
  watched = name: ["Cargo.toml" "Cargo.lock" ".cargo"] ++ foldersOf name;
}
