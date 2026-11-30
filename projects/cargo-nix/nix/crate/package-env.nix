# The variables cargo sets for every rustc invocation of a package.
{lib}: package: src: let
  core = lib.head (lib.splitString "+" package.version);
  numbers = lib.splitString "." (lib.head (lib.splitString "-" core));
  pre = lib.concatStringsSep "-" (lib.tail (lib.splitString "-" core));
in {
  CARGO_PKG_NAME = package.name;
  CARGO_PKG_VERSION = package.version;
  CARGO_PKG_VERSION_MAJOR = lib.elemAt numbers 0;
  CARGO_PKG_VERSION_MINOR = lib.elemAt numbers 1;
  CARGO_PKG_VERSION_PATCH = lib.elemAt numbers 2;
  CARGO_PKG_VERSION_PRE = pre;
  CARGO_PKG_AUTHORS = package.authors or "";
  CARGO_PKG_DESCRIPTION = package.description or "";
  CARGO_PKG_HOMEPAGE = package.homepage or "";
  CARGO_PKG_REPOSITORY = package.repository or "";
  CARGO_PKG_LICENSE = package.license or "";
  CARGO_PKG_LICENSE_FILE = package.license_file or "";
  CARGO_PKG_RUST_VERSION = package.rust_version or "";
  CARGO_PKG_README = package.readme or "";
  CARGO_MANIFEST_DIR = "${src}";
  CARGO_MANIFEST_PATH = "${src}/Cargo.toml";
}
