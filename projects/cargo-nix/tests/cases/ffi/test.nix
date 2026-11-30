# A library with several crate types installs the ones for other languages.
{
  pkgs,
  lib,
  workspace,
  ...
}: {
  facts."a library with an rlib among its crate types gets no LTO" =
    !lib.elem "lto=fat" (workspace.crates {package = "ffi";}).lib.rustcArgs;

  checks.installed = pkgs.runCommand "installed" {} ''
    lib=${workspace.build {package = "ffi";}}/lib
    test -e $lib/libffi.so
    test -e $lib/libffi.a
    test ! -e $lib/libffi.rlib
    touch $out
  '';
}
