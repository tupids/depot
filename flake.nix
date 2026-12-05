{
  # Nix asks before using this cache unless the user is trusted or accept-flake-config is set.
  nixConfig = {
    extra-substituters = ["https://cache.tupids.dev"];
    extra-trusted-public-keys = ["tupids-cache:ictvPKcj2la3pJWzVugj2CgSArJN3bjyw083rKbA/L4="];
  };

  # The pins in .workspace/npins give nixpkgs. This input is there so that a flake which uses this
  # one can replace it with `follows`.
  inputs.nixpkgs = {
    url = "path:./.workspace/unset";
    flake = false;
  };

  outputs = inputs:
    (import ./.workspace {
      top = ./.;
      inherit (inputs) nixpkgs;
    }).flake;
}
