# `cargo clippy`: the same compiler invocations as a build, run through
# clippy-driver with nothing written out.
{
  lib,
  resolved,
  unitsFor,
  join,
  derivationArguments,
  ...
}: args: let
  inherit (resolved args "clippy") crates toolchain;
in
  assert lib.assertMsg (lib.isPath (args.config or ./.) || lib.isString args.config)
  "cargo-nix: `clippy`'s `config` is a clippy configuration file: a path, or a string naming one, such as a file in a fetched source.";
    derivationArguments "clippy" args (join {
      inherit toolchain crates args;
      suffix = "-clippy";
      units = unitsFor {
        inherit crates args;
        verb = "clippy";
        clippy = args.flags or ["-Dwarnings"];
        # Clippy reads its configuration from a directory, as `clippy.toml`.
        clippyConfig =
          if args ? config
          then toolchain.host.pkgs.writeTextDir "clippy.toml" (builtins.readFile args.config)
          else null;
      };
      script = "touch $out";
    })
