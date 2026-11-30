# The omicron revision the test builds. Regenerate Cargo.nix with
# `generate-all` after changing it.
fetchGit {
  url = "https://github.com/oxidecomputer/omicron";
  rev = "0e39fae915f189ab6ee5c3343411a712d98e7591";
}
