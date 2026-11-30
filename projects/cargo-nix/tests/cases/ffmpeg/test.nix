# ffmpeg-sys-next, whose build script runs bindgen against the system's
# ffmpeg.
{
  workspace,
  prints,
  ...
}: {
  checks.runs = prints "${(workspace.extend {crates = import ./crates.nix;}).build {package = "app";}}/bin/app" "avutil 61";

  oracle = [{arguments.packages = ["app"];}];
}
