/**
The generator's building blocks. `nix run github:troymoder/cargo-nix#generate`
is the usual way to run it, and `cargo.cargoNixCheck` checks its output.
*/
{
  lib,
  cargo-nix,
}: let
  generator = import ./generator.nix {inherit lib cargo-nix;};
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
    generator.run {
      inherit (host) pkgs;
      inherit src;
      name = "Cargo.nix";
      script = command: ''
        ${command} --output $out
      '';
    };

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
  cargoMetadata = generator.cargoMetadata;
}
