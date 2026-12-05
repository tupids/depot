{
  lib,
  crystal_1_21,
  pkg-config,
  esbuild,
  git,
  shards,
  sqlite,
  openssl,
  file,
}:

let
  crystal = crystal_1_21;
in
crystal.buildCrystalPackage {
  pname = "patchy";
  version = "1.0.0";
  src = lib.fileset.toSource {
    root = ../..;
    fileset = lib.fileset.unions [
      ../../shard.yml
      ../../shard.lock
      ../../src
      ../../public
      ../../locales
    ];
  };

  doCheck = false;
  doInstallCheck = false;

  nativeBuildInputs = [
    pkg-config
    esbuild
    git
    shards
  ];

  buildInputs = [
    openssl
    sqlite
    file
  ];

  # src/patchy.cr reads its commit, branch and version from git while it compiles, and the build
  # has the files without a repository. This commit stands in for it. Its date is nix's fixed
  # SOURCE_DATE_EPOCH, so patchy reports version 1980.01.01, and its hash changes only when the
  # files do.
  preBuild = ''
    git init --quiet --initial-branch=master
    git add --all
    GIT_AUTHOR_DATE="$SOURCE_DATE_EPOCH +0000" GIT_COMMITTER_DATE="$SOURCE_DATE_EPOCH +0000" \
      git -c user.name=nix -c user.email=nix@localhost commit --quiet --message=nix

    esbuild "./public/-/assets/js/*" --color=false --sourcemap --minify --outdir="./public/-/assets/js-m"
  '';

  meta.mainProgram = "patchy";

  format = "crystal";
  shardsFile = ../../shards.nix;
  crystalBinaries.patchy = {
    src = "src/patchy.cr";
    options = [
      "--release"
      "--progress"
      "--stats"
      "--time"
      "--error-trace"
      "--warnings all"
      "-Dpatchy_minified_js"
    ];
  };
}
