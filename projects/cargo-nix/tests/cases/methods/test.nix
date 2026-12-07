# `methods` adds a method that is given the workspace it is called on. The bin case's workspace is
# enough, so this case has none of its own.
{
  lib,
  cargo-nix,
  toolchain,
  fails,
  ...
}: let
  withMethods = methods:
    cargo-nix.fromCargoLock {
      src = ../bin;
      cargoNix = ../bin/Cargo.nix;
      inherit toolchain methods;
    };

  workspace = withMethods {
    members = cargo: _: lib.attrNames cargo.data.members;
    triple = cargo: _: cargo.platform.triple;
  };
in {
  facts = {
    "an added method reads the workspace" = workspace.members {} == ["hello"];
    "an added method is kept by extend" = (workspace.extend {}).members {} == ["hello"];
    "an added method on a target gets that target's workspace" = workspace.toolchain.cross.triple {} == toolchain.targets.cross.triple;
    "a method the workspace already has is refused" = fails (withMethods {build = _: _: null;}).build;
  };
}
