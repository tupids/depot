/**
Making a workspace. Its commands and methods are in
[Commands](#commands) and [Workspace methods](#workspace-methods).
*/
{
  lib,
  cargo-nix,
}: let
  formatVersion = 1;
  workspace = import ./workspace {inherit lib cargo-nix;};

  # What a generated Cargo.nix calls. The check catches a file from a generator
  # that does not match this library.
  mkWorkspace = data:
    assert lib.assertMsg (data.formatVersion == formatVersion)
    "cargo-nix: Cargo.nix has format ${toString data.formatVersion}, and this library reads format ${toString formatVersion}. Regenerate it."; data;

  options = import ./options/workspace.nix {inherit lib cargo-nix;};
  declare = import ./toolchain/declare.nix {inherit lib cargo-nix;};

  # A workspace from its modules. `extend` makes another with one more.
  fromModules = modules: let
    inherit
      ((lib.evalModules {
        modules = [options] ++ modules;
      }))
      config
      ;
    toolchain = declare config.toolchain;
    # A function such as generateCargoNix makes the file from `src`.
    file =
      if lib.isFunction config.cargoNix
      then
        config.cargoNix {
          inherit toolchain;
          inherit (config) src;
        }
      else config.cargoNix;
  in
    workspace {
      data = import file {
        cargo-nix = {
          inherit mkWorkspace;
        };
        root = config.src;
      };
      generation = {
        inherit (config) src;
        cargoNix = file;
        generated = lib.isFunction config.cargoNix;
      };
      inherit toolchain config;
      inherit
        (config)
        crates
        remapMemberPaths
        pipelining
        coverage
        profile
        ;
      extendWith = module: fromModules (modules ++ [module]);
    };
in {
  /**
  A workspace from a module of its options, listed under
  [Workspace options](#workspace-options): `src`, `cargoNix`, `toolchain`,
  `crates` and its settings. The module is a set, a function of
  `{ lib, config, ... }`, or `imports` of files, as in NixOS. `cargo.extend`
  adds another later.

  # Example

  ```nix
  cargo = cargo-nix.lib.fromCargoLock {
    src = ./.;
    cargoNix = ./Cargo.nix;
    toolchain.pkgs = pkgs;
    crates = { pkgs, ... }: {
      openssl-sys.buildScript = {
        nativeBuildInputs = [ pkgs.buildPackages.pkg-config ];
        buildInputs = [ pkgs.openssl ];
      };
    };
  };
  ```
  */
  fromCargoLock = module: fromModules [module];
}
