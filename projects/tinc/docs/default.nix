# The documentation book, built with mdBook from `docs/src`.
{pkgs}:
pkgs.runCommand "tinc-docs" {
  nativeBuildInputs = [pkgs.mdbook];
  src = pkgs.lib.fileset.toSource {
    root = ../.;
    fileset = pkgs.lib.fileset.unions [
      ./book.toml
      ./src
      ./theme
      # The changelog and annotations pages include these.
      ../crates/tinc/CHANGELOG.md
      ../crates/tinc/annotations.proto
    ];
  };
} ''
  cp -r $src source
  chmod -R u+w source
  # mdBook makes each heading a link, so a link inside one would leave its sidebar entry empty.
  # The release headings of the included changelog keep their text and lose the link and brackets.
  sed -i -E 's/^(#+ )\[([^]]*)\](\([^)]*\))?/\1\2/' source/crates/tinc/CHANGELOG.md
  mdbook build source/docs --dest-dir $out
''
