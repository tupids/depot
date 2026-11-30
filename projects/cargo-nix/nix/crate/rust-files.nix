# The Rust files of one package: its Rust sources and manifests. `target/`,
# `.git` and nested packages, which are packages of their own, are left out,
# and so is every other file, which a crate that reads it has to name in its
# `src`.
{lib}: path: type:
if type == "directory"
then
  !(lib.elem (baseNameOf path) [
      "target"
      ".git"
    ]
    || builtins.pathExists (path + "/Cargo.toml"))
else
  lib.hasSuffix ".rs" path
  || lib.elem (baseNameOf path) [
    "Cargo.toml"
    "Cargo.lock"
  ]
