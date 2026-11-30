/**
The generator's building blocks. `nix run github:troymoder/cargo-nix#generate`
is the usual way to run it, and `cargo.cargoNixCheck` checks its output.
*/
{
  lib,
  cargo-nix,
}: let
  vendor = import ./vendor {inherit lib;};
in {
  /**
  A derivation that is the generated `Cargo.nix`. Given to `fromCargoLock`
  as `cargoNix`, uncalled, the file is generated while Nix evaluates, so
  none is checked in. `cargo.cargoNixCheck` compares a checked-in file with
  it.

  # Inputs

  `toolchain`, `src`
  : Required.

  # Example

  ```nix
  cargo = cargo-nix.lib.fromCargoLock {
    src = ./.;
    cargoNix = cargo-nix.lib.generateCargoNix;
    toolchain.pkgs = pkgs;
  };
  ```
  */
  generateCargoNix = {
    toolchain,
    src,
  }: let
    # The generator runs on the build machine.
    inherit (toolchain.host) host;
  in
    host.pkgs.runCommand "Cargo.nix"
    {
      metadata = cargo-nix.cargoMetadata {
        inherit (host) pkgs;
        inherit src;
      };
      gitLocks =
        builtins.toJSON
        (vendor {
          inherit (host) pkgs;
          lockFile = src + "/Cargo.lock";
        }).gitLocks;
      passAsFile = ["gitLocks"];
    }
    ''
      ${cargo-nix.generatorFor toolchain}/bin/cargo-nix --metadata $metadata --git-locks "$gitLocksPath" --output $out
    '';

  /**
  A derivation holding `cargo metadata --all-features` for a workspace, as
  JSON. Cargo reads only what `cleanMetadataSource` keeps, and the packages
  of `Cargo.lock`, which are fetched as the build fetches them. The JSON names
  a store path, so read it during evaluation with
  `builtins.unsafeDiscardStringContext` before `builtins.fromJSON`.

  # Inputs

  `pkgs`, `src`
  : Required.
  */
  cargoMetadata = {
    pkgs,
    src,
  }: let
    # shortcut: a source that is neither a path nor a filtered source is
    # used whole, so any edit to it reruns cargo.
    workspace =
      if builtins.isPath (src.origSrc or src)
      then cargo-nix.cleanMetadataSource {inherit pkgs src;}
      else src;
    vendored = vendor {
      inherit pkgs;
      lockFile = src + "/Cargo.lock";
    };
  in
    pkgs.runCommand "cargo-metadata.json"
    {
      nativeBuildInputs = [pkgs.cargo];
    }
    ''
      mkdir .cargo
      cp ${vendored.directory}/.cargo/config.toml .cargo/config.toml
      export CARGO_HOME=$PWD/.cargo

      cargo metadata --format-version 1 --all-features --locked --offline --manifest-path ${workspace}/Cargo.toml > $out
    '';

  /**
  The `cargo-nix` generator package, built with this toolchain.
  */
  generatorFor = toolchain: (import ./tools.nix {inherit cargo-nix;} toolchain).cargo-nix;
}
