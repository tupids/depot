# Git dependencies: pinned by tag, by revision and by branch, and one whose
# packages sit in subdirectories of its repository.
{
  pkgs,
  lib,
  cargo-nix,
  toolchain,
  workspace,
  source,
  prints,
  ...
}: let
  git = import ../../../nix/vendor/git.nix {inherit lib;};
  sources = lib.unique (map (package: package.source) (lib.filter (package: package.source.type == "git") (lib.attrValues workspace.data.packages)));
in {
  # Cargo.nix's narHash is what builtins.fetchGit gives for the commit.
  facts."each narHash is the commit's" = lib.all (source: (git.checkout {inherit (source) url rev;}).narHash == source.narHash) sources;

  checks = {
    # The build fetches with pkgs.fetchgit at that narHash, which fails if its
    # files differ from builtins.fetchGit's.
    fetched = pkgs.linkFarm "fetched" (lib.imap0 (index: source: {
        name = toString index;
        path = git.fetch pkgs {inherit (source) url rev narHash;};
      })
      sources);

    runs = prints "${workspace.build {package = "app";}}/bin/app" "failed with 7 8 0.5";

    # Generated during evaluation from vendored copies, where each package's
    # subdirectory comes from where vendoring found it in its repository.
    ifd = prints "${
      (cargo-nix.fromCargoLock {
        src = source;
        cargoNix = cargo-nix.generateCargoNix;
        inherit toolchain;
      }).build
      {package = "app";}
    }/bin/app" "failed with 7 8 0.5";
  };

  # Features, compared with cargo's unit graph.
  oracle = [
    {
      arguments = {
        packages = ["app"];
      };
    }
  ];
}
