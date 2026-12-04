{
  crystal_1_21,
  pkg-config,
  fetchgit,
  git,
  shards,
  sqlite,
  openssl,
  file,
}:

let
  crystal = crystal_1_21;
in
crystal.buildCrystalPackage rec {
  pname = "patchy";
  version = "1.0.0";
  src = fetchgit {
    url = "https://codeberg.org/Fijxu/patchy";
    leaveDotGit = true;
    tag = "${version}";
    hash = "sha256-ZwstAECRcjgec39may3tJD/pD6jIBlEo6yKmoRqeYxQ=";
  };

  doCheck = false;
  doInstallCheck = false;

  nativeBuildInputs = [
    pkg-config
    git
    shards
  ];

  buildInputs = [
    openssl
    sqlite
    file
  ];

  format = "crystal";
  shardsFile = ./shards.nix;
  crystalBinaries.patchy = {
    src = "src/patchy.cr";
    options = [
      "--release"
      "--progress"
      "--stats"
      "--time"
      "--error-trace"
      "--warnings all"
    ];
  };
}
