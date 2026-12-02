# The variables a build for each Rust target needs from outside cargo, which the nix builds
# (nix/lib/toolchain.nix) and the dev shell share. `host` and `wasm` hold the command dev builds a
# package with in the working tree.
{pkgs}: let
  inherit (pkgs) lib;

  hostTriple = pkgs.stdenv.hostPlatform.rust.rustcTarget;

  # crates/vcam's build script reads the kernel's V4L2 header with bindgen, on
  # Linux, and so do the build scripts of v4l2-sys-mit and yuv-sys. glibc's
  # headers have the kernel's in them, and libclang has its own builtin ones.
  bindgen = lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {
    LIBCLANG_PATH = "${pkgs.llvmPackages.libclang.lib}/lib";
    BINDGEN_EXTRA_CLANG_ARGS = "-isystem ${lib.getDev pkgs.glibc}/include";
  };

  # zstd, which packs the pictures the page sends for a camera, is C, and so
  # is the sqlite the page keeps its data in. nix's wrapped compiler only
  # builds for this machine, so the page gets the unwrapped clang.
  wasmCompiler = {
    CC_wasm32_unknown_unknown = "${pkgs.llvmPackages.clang-unwrapped}/bin/clang";
    AR_wasm32_unknown_unknown = "${pkgs.llvmPackages.llvm}/bin/llvm-ar";
  };

  variableOf = triple: name: "CARGO_TARGET_${lib.toUpper (lib.replaceStrings ["-"] ["_"] triple)}_${name}";

  # Dev links the host with wild, through nix's wrapped clang, which gives the
  # binary NixOS's dynamic linker and libraries. A target's rustflags replace
  # .cargo/config.toml's, so its web-sys flag is given again.
  hostLinker = lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {
    ${variableOf hostTriple "LINKER"} = "${pkgs.clang}/bin/clang";
    ${variableOf hostTriple "RUSTFLAGS"} = "--cfg=web_sys_unstable_apis -Clink-arg=--ld-path=${pkgs.wild}/bin/wild";
  };

  # `build` is the command dev runs for one package, and `output` is where
  # cargo leaves the result.
  target = flags: output: {
    build = package: "cargo build ${flags} -p ${package}";
    inherit output;
  };
in {
  inherit bindgen wasmCompiler;

  host = target "--release" "target/release";

  # Dev builds the page with web-dev into target/web, as .cargo/web-dev.toml
  # says, so its builds do not evict the host's in target/.
  wasm =
    target "--config .cargo/web-dev.toml --profile web-dev"
    "target/web/wasm32-unknown-unknown/web-dev";

  # For the dev shell, which builds both.
  variables = bindgen // wasmCompiler // hostLinker;
}
