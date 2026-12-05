{
  workspace.view = true;
  workspace.direnv = true;

  module = {inputs, ...}: {
    perSystem = {pkgs, ...}: let
      # default.nix predates the workspace. It only reads the pins of chatterino's submodules.
      outputs = import ./default.nix {
        npins = inputs;
        inherit pkgs;
      };

      # The package reads the commit of the folder it runs in. The project is in
      # projects/technorino in the monorepo and at the top of its own view.
      generate-stamped = pkgs.writeShellApplication {
        name = "generate-stamped";
        text = ''
          if [ $# -lt 2 ]; then
            top=$(git rev-parse --show-toplevel)
            if [ -d "$top/projects/technorino" ]; then
              cd "$top/projects/technorino"
            else
              cd "$top"
            fi
          fi

          exec ${pkgs.lib.getExe outputs.packages.generate-stamped} "$@"
        '';
      };
    in {
      inherit (outputs) packages;
      apps.generate-stamped.program = generate-stamped;
      devShells.default = pkgs.mkShell {
        inputsFrom = [outputs.packages.default];

        nativeBuildInputs = [
          pkgs.llvmPackages_19.clang-tools
          pkgs.doxygen
          # The app has the built package in it, and the shell would have to build technorino to
          # load. This builds it when the command runs.
          (pkgs.writeShellScriptBin "generate-stamped" ''
            exec nix run "$(git rev-parse --show-toplevel)#technorino/generate-stamped" -- "$@"
          '')
        ];

        shellHook = ''
          unset QT_PLUGIN_PATH
          unset QT_QPA_PLATFORM_PLUGIN_PATH

          export LD_LIBRARY_PATH="${pkgs.lib.makeLibraryPath [pkgs.libpulseaudio]}:$LD_LIBRARY_PATH"

          export NIX_BUILD_TOP="$PWD/build"

          alias configure="cmake -DCMAKE_BUILD_TYPE=Debug -DCMAKE_EXPORT_COMPILE_COMMANDS=1 -DBUILD_WITH_QT6=1 -DBUILD_TESTS=1 -DCHATTERINO_SPELLCHECK=1 -DCHATTERINO_NIGHTLY_BUILD=1 .."

          mkdir -p "$NIX_BUILD_TOP"
          cd $NIX_BUILD_TOP
        '';
      };
      buildJobs = outputs.packages;
    };
  };
}
