# Every package of a Cargo.lock as a directory source, so `cargo metadata
# --offline` resolves the workspace inside a sandbox. crates.io packages are
# the unpacked crates the build uses, and git packages are vendored per
# repository by git.nix, as nixpkgs' importCargoLock does.
{lib}: {
  pkgs,
  lockFile,
}: let
  packages = (lib.importTOML lockFile).package or [];
  cratesIo = lib.filter (package: package.source or null == "registry+https://github.com/rust-lang/crates.io-index") packages;
  gitPackages = lib.filter (package: lib.hasPrefix "git+" (package.source or "")) packages;

  git = import ./git.nix {inherit lib;};

  # The work on a repository is done once per commit.
  commitOf = package: let
    source = git.parse package.source;
  in "${source.url}#${source.rev}";
  repositories = lib.mapAttrs (lib.const (git.repository pkgs)) (lib.groupBy commitOf gitPackages);

  # Cargo treats each git source in Cargo.lock as its own, even two at one
  # commit, such as with and without `?rev=`. Each gets its own directory
  # source, which also keeps two repositories with a package of the same name
  # and version apart.
  sources = lib.imap1 (index: listed: {
    name = "git-${toString index}";
    source = git.parse (lib.head listed).source;
    crates = map (package: lib.nameValuePair "${package.name}-${package.version}" repositories.${commitOf package}.crates."${package.name}-${package.version}") listed;
  }) (lib.attrValues (lib.groupBy (package: package.source) gitPackages));

  # Cargo matches a replaced git source by its url and kind of reference.
  gitConfig =
    lib.concatMapStrings (entry: ''
      [source.${entry.name}]
      git = ${builtins.toJSON entry.source.url}
      ${lib.concatStrings (lib.mapAttrsToList (kind: name: "${kind} = ${builtins.toJSON name}\n") entry.source.query)}replace-with = "vendored-${entry.name}"

      [source.vendored-${entry.name}]
      directory = "$out/${entry.name}"

    '')
    sources;
in {
  directory = pkgs.runCommand "cargo-vendor" {} ''
    mkdir -p $out/.cargo $out/crates-io
    ${lib.concatMapStrings (package: let
        id = "${package.name}-${package.version}";
        unpacked = import ./crates-io.nix {
          inherit pkgs;
          inherit (package) name version;
          sha256 = package.checksum;
        };
      in ''
        mkdir $out/crates-io/${id}
        cp -rs ${unpacked}/. $out/crates-io/${id}
        chmod u+w $out/crates-io/${id}
        printf '{"files":{},"package":"%s"}' ${package.checksum} > $out/crates-io/${id}/.cargo-checksum.json
      '')
      cratesIo}
    ${lib.concatMapStrings (entry: ''
        mkdir $out/${entry.name}
        ${lib.concatMapStrings (crate: ''
            ln -s ${crate.value} $out/${entry.name}/${crate.name}
          '')
          entry.crates}
      '')
      sources}
    cat > $out/.cargo/config.toml <<EOF
    [source.crates-io]
    replace-with = "vendored-crates-io"

    [source.vendored-crates-io]
    directory = "$out/crates-io"

    ${gitConfig}
    EOF
  '';

  # What the generator needs about each repository, given with `--git-locks`
  # where it cannot fetch: its narHash, and where its packages are.
  gitLocks =
    lib.mapAttrsToList (_: repository: {
      inherit (repository.source) url rev;
      inherit (repository.checkout) narHash;
      locations = "${repository.locations}";
    })
    repositories;
}
