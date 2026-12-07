# The programs a compile environment can be run with. Each takes its own
# arguments, then the environment from nix/crate/compile-env.nix, and returns
# the call that nix/crate/rustc-unit.nix runs.
{lib}: {
  rustc = import ./rustc.nix {inherit lib;};
  clippy = import ./clippy.nix {inherit lib;};
  rustdoc = import ./rustdoc.nix {inherit lib;};
}
