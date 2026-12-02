# `bootstrap` applies the bootstrap deployment and `deploy` the others, from this checkout and as
# an admin (admin.sh).
{pkgs}: let
  script = name: file:
    pkgs.writeShellApplication {
      inherit name;
      runtimeInputs = [pkgs.git pkgs.gh pkgs.jq pkgs.curl pkgs.sops pkgs.awscli2];
      text = ''
        account=${(import ../settings.nix).cloudflareAccountId}
        ${builtins.readFile ./admin.sh}
        ${builtins.readFile file}
      '';
    };
in {
  bootstrap = script "bootstrap" ./bootstrap.sh;
  deploy = script "deploy" ./deploy.sh;
}
