# The book, built with mdBook.
{pkgs}:
pkgs.runCommand "brawl-docs" {
  nativeBuildInputs = [pkgs.mdbook pkgs.mdbook-d2 pkgs.d2];
  src = pkgs.lib.fileset.toSource {
    root = ./.;
    fileset = pkgs.lib.fileset.unions [./book.toml ./src];
  };
} ''
  cp -r $src book && chmod -R u+w book
  mdbook build book --dest-dir $out
''
