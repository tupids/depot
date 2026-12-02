# A toolchain's platforms from a toolchain module, for std's build, which
# needs a toolchain without a workspace.
{
  lib,
  cargo-nix,
}: module:
import ./declare.nix {inherit lib cargo-nix;}
(lib.evalModules {
  modules = [
    (import ../options/toolchain.nix {inherit lib cargo-nix;})
    module
  ];
})
.config
