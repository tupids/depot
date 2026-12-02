# The workspace's Cargo.lock is vendored once, for cargo's offline `metadata` and for the
# generator's `--git-locks`.
{
  lib,
  cargo-nix,
}: let
  vendor = import ./vendor {inherit lib;};

  metadataOf = {
    pkgs,
    src,
    vendored,
  }: let
    # shortcut: a source that is neither a path nor a filtered source is
    # used whole, so any edit to it reruns cargo.
    workspace =
      if builtins.isPath (src.origSrc or src)
      then cargo-nix.cleanMetadataSource {inherit pkgs src;}
      else src;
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

  vendorOf = pkgs: src:
    vendor {
      inherit pkgs;
      lockFile = src + "/Cargo.lock";
    };
in {
  cargoMetadata = {
    pkgs,
    src,
  }:
    metadataOf {
      inherit pkgs src;
      vendored = vendorOf pkgs src;
    };

  # `script` is a function from the generator's command line, with its inputs filled in, to the
  # derivation's build script.
  run = {
    pkgs,
    src,
    name,
    attrs ? {},
    script,
  }: let
    vendored = vendorOf pkgs src;
  in
    pkgs.runCommand name (attrs
      // {
        metadata = metadataOf {inherit pkgs src vendored;};
        gitLocks = builtins.toJSON vendored.gitLocks;
        passAsFile = ["gitLocks"];
      })
    (script ''${(cargo-nix.toolsFor pkgs).cargo-nix}/bin/cargo-nix --metadata $metadata --git-locks "$gitLocksPath"'');
}
