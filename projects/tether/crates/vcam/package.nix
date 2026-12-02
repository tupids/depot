{
  rust-workspace,
  targets,
}: let
  inherit (targets) host;

  # libvcam.so, in its lib folder.
  vcam = rust-workspace.host.build {package = "vcam";};
in {
  packages = {inherit vcam;};

  # The argument is nix/dev/helpers.nix. A running emulator picks up a new
  # build only when it restarts.
  dev = {
    built,
    out,
    ...
  }:
    built "vcam" {
      command = host.build "vcam";
      from = "${host.output}/libvcam.so";
      to = "${out "vcam"}/libvcam.so";
      sources = rust-workspace.watched "vcam";
    };
}
