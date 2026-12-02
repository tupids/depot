{
  pkgs,
  mkDprint,
  # The npins pins, which hold the plugins nixpkgs does not package.
  pins,
  # A rust toolchain with rustfmt, for the exec plugin.
  rust,
}:
mkDprint {
  inherit pkgs;
  src = ../.;
  plugins = with pkgs.dprint-plugins; [
    dprint-plugin-biome
    dprint-plugin-markdown
    dprint-plugin-ruff
    dprint-plugin-toml
    g-plane-malva # SCSS
    g-plane-markup_fmt # HTML
    pins.dprint-plugin-alejandra
    pins.dprint-plugin-shfmt
    {
      name = "dprint-plugin-exec";
      version = "0.9.0";
      zip = pins."dprint-plugin-exec-${pkgs.stdenv.hostPlatform.system}";
    }
  ];
  path = [rust];
}
