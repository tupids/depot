# A crates.io package, unpacked. The build and the vendor directory for `cargo
# metadata` both use this, so each crate is fetched once.
{
  pkgs,
  name,
  version,
  sha256,
}: let
  id = "${name}-${version}";
in
  pkgs.runCommand "${id}-src"
  {
    crate = pkgs.fetchurl {
      name = "${id}.crate";
      url = "https://static.crates.io/crates/${name}/${id}.crate";
      inherit sha256;
    };
  }
  ''
    mkdir $out
    tar -xzf $crate -C $out --strip-components=1
  ''
