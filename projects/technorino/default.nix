# Every argument falls back to the pins in ./.workspace/npins, which this folder has when it is
# checked out on its own.
{
  npins ? import ./.workspace/npins,
  system ? builtins.currentSystem,
  pkgs ? import npins.nixpkgs {inherit system;},
  gitHash ? "",
  date ? "",
}: let
  inherit (pkgs) lib;

  # The git submodules of upstream chatterino, pinned in npins at the commits the gitlinks recorded.
  submodules = {
    "cmake/sanitizers-cmake" = npins.sanitizers-cmake;
    "lib/WinToast" = npins.wintoast;
    "lib/certify" = npins.certify;
    "lib/expected-lite" = npins.expected-lite;
    "lib/googletest" = npins.googletest;
    "lib/kimageformats" = npins.kimageformats;
    "lib/libcommuni" = npins.libcommuni;
    "lib/lua/src" = npins.lua;
    "lib/magic_enum" = npins.magic_enum;
    "lib/miniaudio" = npins.miniaudio;
    "lib/rapidjson" = npins.rapidjson;
    "lib/serialize" = npins.serialize;
    "lib/settings" = npins.settings;
    "lib/signals" = npins.signals;
    "lib/sol2" = npins.sol2;
    "lib/twitch-eventsub-ws/lib/date" = npins.date;
    "lib/twitch-eventsub-ws/lib/fmt" = npins.fmt;
    "tools/crash-handler" = npins.crash-handler;
  };

  technorino =
    (pkgs.chatterino2.buildChatterino {
      enableAvifSupport = true;
    }).overrideAttrs (finalAttrs: prev: {
      pname = "technorino";
      version = "unstable";

      buildInputs =
        prev.buildInputs
        ++ [
          pkgs.hunspell
        ];

      src = pkgs.nix-gitignore.gitignoreSourcePure [
        "*build-*/"
        "result"
        "*-source/"
        ".git"
        ".modules/"
        ".workspace/"
      ] ./.;

      postUnpack = lib.concatStrings (lib.mapAttrsToList (path: pin: ''
          rm -rf "$sourceRoot/${path}"
          cp -r ${pin} "$sourceRoot/${path}"
          chmod -R u+w "$sourceRoot/${path}"
        '')
        submodules);

      patches = [
        ./.patches/nix-cmake-date.patch
      ];

      preConfigure = ''
        export GIT_HASH="${builtins.substring 0 9 gitHash}"
        export GEN_DATE="${date}"
        echo GIT_HASH=$GIT_HASH
        echo GEN_DATE=$GEN_DATE
      '';

      cmakeFlags =
        prev.cmakeFlags
        ++ [
          (lib.cmakeBool "CHATTERINO_SPELLCHECK" true)
          (lib.cmakeBool "CHATTERINO_NIGHTLY_BUILD" true)
        ];

      postInstall = ''
        echo "nightly" > $out/bin/modes
      '';
    });
in {
  packages.default = technorino;
}
