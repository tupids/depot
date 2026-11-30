# A toolchain's platforms from a toolchain module, for code inside cargo-nix
# that needs a toolchain without a workspace: std's, and the generator's.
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
