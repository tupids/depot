# openssl-sys finds OpenSSL through pkg-config.
{pkgs, ...}: {
  openssl-sys.buildScript.run = {
    nativeBuildInputs = [pkgs.pkg-config];
    buildInputs = [pkgs.openssl];
  };
}
