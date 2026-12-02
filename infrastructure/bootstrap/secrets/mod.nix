# `nix run .#infrastructure/bootstrap/secrets` opens secrets.json in your editor, and with `update`
# encrypts it again for the keys now in .sops.yaml.
{
  location = "infrastructure/bootstrap/secrets";

  outputs = {eachSystem, ...}:
    eachSystem ({pkgs, ...}: {
      packages.default = pkgs.writeShellApplication {
        name = "secrets";
        runtimeInputs = [pkgs.git pkgs.sops];
        # sops looks for .sops.yaml from the folder it runs in.
        text = ''
          cd "$(git rev-parse --show-toplevel)/infrastructure/bootstrap/secrets"

          case ''${1:-edit} in
            edit) exec sops secrets.json ;;
            update) exec sops updatekeys secrets.json ;;
            *)
              echo "Usage: secrets [edit|update]" >&2
              exit 1
              ;;
          esac
        '';
      };
    });
}
