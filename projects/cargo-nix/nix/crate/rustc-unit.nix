# One compiler call, as one derivation. The caller makes the call with a driver from
# nix/crate/drivers/, and this joins its flag and variable sets and runs its command.
{lib}: let
  compileEnv = import ./compile-env.nix {inherit lib;};
in
  {
    name,
    call,
    # Paths of the package's binaries, by bin name.
    binaries ? {},
  }:
    call.toolchain.pkgs.stdenv.mkDerivation (call.attrs
      // {
        inherit name binaries;
        inherit (call) linkKind driver nativeBuildInputs;
        __structuredAttrs = true;

        # The call, for a tool that compiles the same way outside this
        # derivation.
        passthru.compileEnv = compileEnv.describe call;

        env = compileEnv.joinEnv call.env;

        # What this unit is, for an override that should only change some of a
        # crate's units.
        unitMode = call.mode;
        targetKind = call.kind;

        rustcArgs = compileEnv.joinFlags call.flags;

        # Fixup is for what gets installed. Stripping an rlib would damage the
        # metadata rustc reads from it.
        phases =
          [
            "buildPhase"
          ]
          ++ lib.optionals (call.linkKind != "rlib" && call.linkKind != "doc" && call.kind != "custom-build") ["fixupPhase"];

        dontStrip = call.keepsDebug;

        buildPhase = ''
          runHook preBuild
          ${compileEnv.applyBuildOutputs}
          # A bin name can contain a hyphen, which a shell variable cannot, so
          # these go to rustc through env.
          binaryVariables=()
          for binary in "''${!binaries[@]}"; do
            binaryVariables+=("CARGO_BIN_EXE_$binary=''${binaries[$binary]}")
          done

          ${call.command}
          runHook postBuild
        '';
      })
