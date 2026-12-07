# cargo-deny reads the deny.toml in the workspace, which allows itoa's
# licenses. ban-itoa.toml, given with `config`, bans it.
{
  pkgs,
  workspace,
  ...
}: {
  checks = {
    passes = workspace.deny {};
    banned = let
      failure = pkgs.testers.testBuildFailure (workspace.deny {
        checks = ["bans"];
        config = ./ban-itoa.toml;
      });
    in
      pkgs.runCommand "banned" {} ''
        grep -q "crate 'itoa = 1.0.19' is explicitly banned" ${failure}/testBuildFailure.log
        touch $out
      '';
  };
}
