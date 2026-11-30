# cargo's cfg expressions, as cfg tables in a cargo configuration use them,
# evaluated against a cfg set.
{
  lib,
  fails,
  ...
}: let
  inherit (import ../../../nix/toolchain/cfg-expression.nix {inherit lib;}) matches;
  cfg = {
    names = ["unix"];
    values = {
      target_os = ["linux"];
      target_arch = ["x86_64"];
      target_feature = [
        "sse"
        "sse2"
      ];
    };
  };
  holds = text: matches text cfg;
in {
  facts = {
    "a name that is set holds" = holds "cfg(unix)";
    "a name that is not set does not hold" = !holds "cfg(windows)";
    "a key with its value holds" = holds ''cfg(target_os = "linux")'';
    "a key with another value does not hold" = !holds ''cfg(target_os="macos")'';
    "any of several values of a key holds" = holds ''cfg(target_feature = "sse2")'';
    "not inverts" = holds "cfg(not(windows))";
    "all needs every operand" = !holds ''cfg(all(unix, target_arch = "aarch64"))'';
    "any needs one operand" = holds ''cfg(any(windows, target_arch = "x86_64"))'';
    "an empty all holds" = holds "cfg(all())";
    "an empty any does not hold" = !holds "cfg(any())";
    "a trailing comma is accepted" = holds "cfg(all(unix,))";
    "nesting works" = holds ''cfg(all(not(windows), any(target_os = "macos", target_os = "linux")))'';
    "an unclosed expression is refused" = fails (holds "cfg(unix");
    "not with two operands is refused" = fails (holds "cfg(not(unix, windows))");
    "stray text is refused" = fails (holds "cfg(unix) !");
  };
}
