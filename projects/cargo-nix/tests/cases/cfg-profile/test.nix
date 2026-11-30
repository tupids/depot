# cfgs that a profile or a test build changes. Cargo matches dependency
# tables against plain `rustc --print cfg`, so there `debug_assertions` and
# `panic = "unwind"` always hold, and `test` and `proc_macro` never do. A
# build script is told the profile's `debug_assertions`, and still
# `panic = "unwind"`.
{
  workspace,
  prints,
  ...
}: let
  build = profile:
    workspace.build {
      package = "app";
      inherit profile;
    };
in {
  checks = {
    script-dev = prints "${build "dev"}/bin/app" "debug_assertions true panic unwind";
    script-release = prints "${build "release"}/bin/app" "debug_assertions false panic unwind";
  };

  oracle = [
    {arguments.packages = ["app"];}
    {
      arguments = {
        packages = ["app"];
        tests = true;
      };
    }
    {
      arguments.packages = ["app"];
      release = true;
    }
  ];
}
