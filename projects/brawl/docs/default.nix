# The book, built with mdBook.
{pkgs}:
pkgs.runCommand "brawl-docs" {
  nativeBuildInputs = [pkgs.mdbook pkgs.mdbook-mermaid];
  src = pkgs.lib.fileset.toSource {
    root = ./.;
    fileset = pkgs.lib.fileset.unions [./book.toml ./src];
  };
} ''
  cp -r $src book && chmod -R u+w book
  mdbook-mermaid install book
  mdbook build book --dest-dir $out
''
