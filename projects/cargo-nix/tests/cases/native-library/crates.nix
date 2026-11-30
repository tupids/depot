# The crates module that finds nixpkgs' zlib.
{pkgs, ...}: {
  libz-sys.buildScript.run = {
    nativeBuildInputs = [pkgs.pkg-config];
    buildInputs = [pkgs.zlib];
  };
}
