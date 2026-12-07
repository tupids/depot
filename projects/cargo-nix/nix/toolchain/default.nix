/**
The rustc cfg table, and reading a compiler's own. The toolchain itself is
the workspace's `toolchain` option, listed under
[Toolchain options](#toolchain-options).
*/
{
  lib,
  cargo-nix,
}: {
  /**
  `rustc --print cfg` for every triple nixpkgs' rustc knows, as
  `{ names = [ … ]; values = { key = [ … ]; }; }` per triple. Cargo matches
  platform-specific dependencies against these. Each platform's `cfg`
  defaults to its triple's entry.

  # Example

  ```nix
  cargo-nix.lib.targets.aarch64-unknown-linux-gnu
  => {
    names = [ "debug_assertions" "unix" ];
    values = {
      target_arch = [ "aarch64" ];
      target_os = [ "linux" ];
      target_env = [ "gnu" ];
      target_family = [ "unix" ];
      target_feature = [ "neon" … ];
      panic = [ "unwind" ];
      …
    };
  }

  # A board with its own target spec, which the table lacks, described as
  # the triple it is closest to, so its dependency tables match.
  toolchain.targets.board = {
    triple = "aarch64-myboard-linux-gnu";
    pkgs = pkgs.pkgsCross.aarch64-multiplatform;
    cfg = lib.recursiveUpdate cargo-nix.lib.targets.aarch64-unknown-linux-gnu {
      values.target_vendor = [ "myboard" ];
    };
  };
  ```
  */
  targets = import ./targets.nix;

  /**
  The cfg set a compiler prints for a triple, read during evaluation from a
  derivation that runs `rustc --print cfg --target <triple>`, so through import
  from derivation. For a platform's `cfg` when the table does not match the
  compiler, such as a triple nixpkgs' rustc does not know.

  # Inputs

  `pkgs`, `rustc`, `triple`
  : Required.

  # Example

  ```nix
  toolchain.targets.board = {
    triple = "aarch64-myboard-linux-gnu";
    cfg = cargo-nix.lib.rustcCfg {
      inherit pkgs;
      rustc = myRustc;
      triple = "aarch64-myboard-linux-gnu";
    };
  };
  ```
  */
  rustcCfg = (import ./rustc-cfg.nix {inherit lib;}).forTriple;

  /**
  A Rust release from the official builds, read from a rust-toolchain.toml,
  for a dev shell or a package outside a workspace. A workspace takes the
  file as its toolchain's `rustToolchain` instead. The file's `components`,
  with those of its `profile`, and its `targets` are all anything made from
  it may use: asking for another fails evaluation.

  # Inputs

  `pkgs`
  : The package set of the machine the compiler runs on.

  `toolchain`
  : A rust-toolchain.toml, or its `[toolchain]` table as a set.

  # Output

  `version`
  : The release.

  `slice { targets ? [ ]; tools ? [ ]; }`
  : A toolchain with rustc, std for `targets`, and any of the `tools`
    `rustdoc`, `clippy`, `cargo`, `rustfmt`, `rust-analyzer`, `rust-src` and
    `llvm-tools`.

  `full`
  : The slice with everything the file lists, for a dev shell.

  # Example

  ```nix
  rust = cargo-nix.lib.rustToolchain {
    inherit pkgs;
    toolchain = ./rust-toolchain.toml;
  };

  devShells.default = pkgs.mkShell { packages = [ rust.full ]; };
  ```
  */
  rustToolchain = {
    pkgs,
    toolchain,
  }:
    import ./rust {inherit lib;} {
      inherit pkgs toolchain;
      manifests = cargo-nix.rustManifests;
    };
}
