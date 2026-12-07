# clippy-driver: rustc's check of a target, with clippy's lints.
{lib}: let
  rustc = import ./rustc.nix {inherit lib;};
in
  {
    # Clippy's flags, after rustc's.
    flags,
    # The directory holding the clippy.toml clippy finds for the crate, or
    # null.
    config ? null,
  }: environment: let
    checked = rustc {check = true;} environment;
    clippy = environment.toolchain.clippy;
  in
    checked
    // {
      driver = "clippy-driver";
      rustc = clippy;
      nativeBuildInputs = [clippy];
      mode = "clippy";
      nameSuffix = "-clippy";
      flags = checked.flags // {output = checked.flags.output ++ flags;};
      env = checked.env // {driver = lib.optionalAttrs (config != null) {CLIPPY_CONF_DIR = config;};};
    }
