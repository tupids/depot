# The nixpkgs platform for a triple other than the package set's own. nixpkgs
# calls wasm32-unknown-unknown `wasm32-unknown-none`.
{lib}: triple: let
  parsed = builtins.tryEval (
    let
      platform = lib.systems.elaborate {config = triple;};
    in
      builtins.seq platform.rust.rustcTarget platform
  );
in
  if triple == "wasm32-unknown-unknown"
  then lib.systems.elaborate lib.systems.examples.wasm32-unknown-none
  else if parsed.success && parsed.value.rust.rustcTarget == triple
  then parsed.value
  else throw "cargo-nix: nixpkgs has no platform for `${triple}`, so give the toolchain `pkgs` for it"
