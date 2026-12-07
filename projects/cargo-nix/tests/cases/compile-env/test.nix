# `compileEnv` compiles a crate of the caller's against a package: its lib and dependencies, its
# dev-dependencies, and what its build script printed.
{
  pkgs,
  workspace,
  fails,
  ...
}: let
  environment = workspace.compileEnv {package = "shown";};
in {
  facts = {
    "compileEnv refuses an argument of another command" = fails (workspace.compileEnv {
      package = "shown";
      testArgs = [];
    });
    "compileEnv needs one package" = fails (workspace.compileEnv {});
  };

  checks.compiles-against =
    pkgs.runCommand "compiles-against" {
      nativeBuildInputs = [environment.rustc];
      inherit (environment) env;
    } ''
      ${environment.setup}
      cat > uses.rs <<'RUST'
      #[test]
      fn links() {
          assert_eq!(shown::shown(), 42);
          assert_eq!(dev_helper::DEV, "dev");
          assert_eq!(env!("SHOWN_ENV"), "from-build-script");
          assert!(cfg!(shown_built));
      }
      RUST
      rustc "''${rustcArgs[@]}" --crate-name uses --edition 2021 --test uses.rs -o uses
      ./uses
      touch $out
    '';
}
