# `cargo check`: the compiler invocations of a build, stopping once each
# crate's metadata is written, with nothing linked.
{
  resolved,
  unitsFor,
  join,
  derivationArguments,
  ...
}: args: let
  inherit (resolved args "check") crates toolchain;
in
  derivationArguments "check" args (join {
    inherit toolchain crates args;
    suffix = "-check";
    units = unitsFor {
      inherit crates args;
      verb = "check";
      check = true;
    };
    script = "touch $out";
  })
