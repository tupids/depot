# Every argument falls back to the pins in ./.workspace/npins, which this folder has when it is
# checked out on its own.
{
  npins ? import ./.workspace/npins,
  system ? builtins.currentSystem,
  pkgs ? import npins.nixpkgs {inherit system;},
}: let
  inherit (pkgs) lib;

  # The git submodules of upstream chatterino, pinned in npins at the commits the gitlinks recorded.
  # sanitizers-cmake, WinToast, googletest and crash-handler are left out, because CMakeLists.txt
  # only reads them for sanitizer, Windows, test and crashpad builds.
  submodules = {
    "lib/certify" = npins.certify;
    "lib/expected-lite" = npins.expected-lite;
    "lib/kimageformats" = npins.kimageformats;
    "lib/libcommuni" = npins.libcommuni;
    "lib/lua/src" = npins.lua;
    "lib/magic_enum" = npins.magic_enum;
    "lib/miniaudio" = npins.miniaudio;
    "lib/sol2" = npins.sol2;
    "lib/twitch-eventsub-ws/lib/date" = npins.date;
    "lib/twitch-eventsub-ws/lib/fmt" = npins.fmt;
  };

  # CMakeLists.txt asks find_package for rapidjson and the pajlada libraries before it reads their
  # folders in lib/, so these are built once and installed like any other system library.
  pajlada = name: attrs:
    pkgs.stdenv.mkDerivation ({
        pname = "pajlada-${name}";
        version = "unstable";
        src = npins.${name};
        nativeBuildInputs = [pkgs.cmake];
        checkInputs = [pkgs.gtest];
        doCheck = true;
      }
      // attrs);

  signals = pajlada "signals" {};

  # Its tests stay off, as upstream has them. tests/src/variant.cpp at this pin only compiles with
  # PAJLADA_SERIALIZE_VERBOSE_TESTS, which is the flag that includes rapidjson/prettywriter.h.
  serialize = pajlada "serialize" {};

  # Its tests need a debug build. Remove.Invalidated expects an assert to fire, and nix builds
  # Release, where NDEBUG removes it.
  settings = pajlada "settings" {
    buildInputs = [pkgs.rapidjson signals serialize];
    cmakeFlags = [
      (lib.cmakeBool "PAJLADA_SETTINGS_BUILD_TESTS" false)
      (lib.cmakeBool "PAJLADA_SETTINGS_SHARED_LIBS" false)
    ];
  };

  # Nothing in the build depends on the commit, so a new commit does not rebuild it.
  # `generate-stamped` below makes the copy that has the commit in it.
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
          pkgs.rapidjson
          signals
          serialize
          settings
        ];

      src = lib.fileset.toSource {
        root = ./.;
        fileset = lib.fileset.unions [
          ./CMakeLists.txt
          ./cmake
          ./lib
          ./resources
          ./src
        ];
      };

      postUnpack = lib.concatStrings (lib.mapAttrsToList (path: pin: ''
          rm -rf "$sourceRoot/${path}"
          mkdir -p "$sourceRoot/${dirOf path}"
          cp -r ${pin} "$sourceRoot/${path}"
          chmod -R u+w "$sourceRoot/${path}"
        '')
        submodules);

      # CMakeLists.txt puts today's date into the binary without this.
      CHATTERINO_SKIP_DATE_GEN = "1";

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

  # The builder of the stamped package: a copy of `technorino` with $commit and $date in the
  # .buildinfo slot that src/common/Version.cpp reads.
  stamp = pkgs.writeShellApplication {
    name = "technorino-stamp";
    runtimeInputs = with pkgs; [binutils coreutils findutils gawk gnugrep gnused];
    text = ''
      # nix gives the builder these three.
      : "''${commit:?}" "''${date:?}" "''${out:?}"

      info="$commit $date"
      if [ ''${#info} -gt 63 ]; then
        echo "\"$info\" is longer than the 63 bytes the slot holds" >&2
        exit 1
      fi

      cp -r ${technorino} "$out"
      chmod -R u+w "$out"

      # The Qt wrapper runs the binary by its store path, so the copy has to name itself. The two
      # paths are equally long because the packages have the same name, which lets sed replace
      # one with the other inside the compiled wrapper.
      if [ ''${#out} -ne ${toString (builtins.stringLength "${technorino}")} ]; then
        echo "$out and ${technorino} differ in length" >&2
        exit 1
      fi

      grep -rlF ${technorino} "$out" | xargs sed -i "s|${technorino}|$out|g"

      binary=$out/bin/.chatterino-wrapped
      offset=$(objdump -h "$binary" | awk '$2 == ".buildinfo" && $3 == "00000040" {print $6}')
      if [ -z "$offset" ]; then
        echo "$binary has no 64 byte .buildinfo section" >&2
        exit 1
      fi

      # objcopy --update-section would write the whole file again, and it lays out a binary that
      # patchelf has changed differently. This replaces the 64 bytes of the slot and nothing else.
      # conv=sync fills the rest of the slot with NUL bytes.
      printf '%s' "$info" \
        | dd of="$binary" bs=64 count=1 seek="$((16#$offset))" \
          oflag=seek_bytes iflag=fullblock conv=notrunc,sync status=none
    '';
  };

  # Builds the stamped package and prints its store path. CI runs it when it deploys:
  #   nix run .#generate-stamped [commit] [date]
  # Without them it takes the last commit that changed the current folder. The derivation is made
  # when this runs because a flake output cannot take the commit as an argument.
  generate-stamped = pkgs.writeShellApplication {
    name = "generate-stamped";
    text = ''
      commit=''${1-$(git log -1 --format=%h --abbrev=9 -- .)}
      date=''${2-$(git log -1 --format=%cs -- .)}

      exec nix-build --no-out-link --argstr commit "$commit" --argstr date "$date" -E '
        {commit, date}:
          derivation {
            inherit commit date;
            name = "${technorino.name}";
            system = "${pkgs.stdenv.hostPlatform.system}";
            builder = builtins.storePath "${lib.getExe stamp}";
          }
      '
    '';
  };
in {
  packages.default = technorino;
  packages.generate-stamped = generate-stamped;
}
