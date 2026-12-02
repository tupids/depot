# Regenerates every checked-in Cargo.nix with the generator built from this checkout.
# `generate-all --check` only checks them.
{pkgs}:
pkgs.writeShellApplication {
  name = "generate-all";
  runtimeInputs = [
    pkgs.git
    pkgs.alejandra
    pkgs.gnutar
    pkgs.nix
  ];
  text = ''
    # cargo-nix is at projects/cargo-nix in the monorepo and at the top of its own josh view.
    root=$(git rev-parse --show-toplevel)
    if [[ -d "$root/projects/cargo-nix" ]]; then
      root="$root/projects/cargo-nix"
    fi

    cargo build --quiet --manifest-path "$root/cargo-nix/Cargo.toml"
    find "$root/cargo-nix" "$root/tests/cases" -name Cargo.lock -not -path '*/target/*' -print0 |
      while IFS= read -r -d "" lock; do
        "$root/cargo-nix/target/debug/cargo-nix" --manifest-path "$(dirname "$lock")/Cargo.toml" --formatter "alejandra --quiet" "$@"
      done

    # rust-src's manifest uses a cargo feature that stable cargo only reads when bootstrapping.
    RUSTC_BOOTSTRAP=1 "$root/cargo-nix/target/debug/cargo-nix" --manifest-path ${pkgs.rustPlatform.rustLibSrc}/Cargo.toml \
      --output "$root/tests/cases/build-std/Cargo.rust-src.nix" --formatter "alejandra --quiet" "$@"

    # Omicron is fetched when the script runs, so that evaluating the dev shell does not fetch it.
    omicron=$(nix eval --raw --file "$root/tests/omicron/source.nix" outPath)
    "$root/cargo-nix/target/debug/cargo-nix" --manifest-path "$omicron/Cargo.toml" \
      --output "$root/tests/omicron/Cargo.nix" --formatter "alejandra --quiet" "$@"
  '';
}
