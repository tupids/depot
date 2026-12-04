# The `tupids` command of the tools shell, which is .workspace/tupids.py with what it needs to know
# about this checkout.
{
  pkgs,
  # The modules of the checkout, each with the `name` its flake outputs carry, its `dir`, its
  # `apps`, which is the description of each app by name, and `hooks`, true if it has git hooks.
  modules,
}: let
  inherit (pkgs) lib;

  data = pkgs.writeText "tupids.json" (builtins.toJSON {
    inherit (pkgs.stdenv.hostPlatform) system;
    inherit modules;
  });
in
  pkgs.runCommand "tupids" {
    nativeBuildInputs = [pkgs.makeWrapper pkgs.installShellFiles];
    meta.mainProgram = "tupids";
  } ''
    # Without -I python puts the script's folder on its import path. That folder is /nix/store,
    # and looking through it made every start, and so every completion, take 150 ms longer.
    makeWrapper ${pkgs.python3.withPackages (p: [p.typer p.prompt-toolkit])}/bin/python $out/bin/tupids \
      --add-flags "-I ${./tupids.py}" \
      --set TUPIDS_DATA ${data} \
      --prefix PATH : ${lib.makeBinPath [pkgs.git pkgs.npins]}

    # A dev shell puts the share/ folder of its packages in XDG_DATA_DIRS, where bash-completion
    # looks. Other shells load theirs after `tupids --install-completion`.
    #
    # Typer's scripts for bash and fish offer file names when tupids has nothing to suggest, such
    # as for the app of a module that has none. tupids takes no files, so that part is cut out.
    installShellCompletion --cmd tupids \
      --bash <(_TUPIDS_COMPLETE=source_bash $out/bin/tupids | sed 's/ -o default//') \
      --zsh <(_TUPIDS_COMPLETE=source_zsh $out/bin/tupids) \
      --fish <(_TUPIDS_COMPLETE=source_fish $out/bin/tupids | sed 's/ --condition ".*"$//')

    # Fails the build if Typer changes the form of its scripts and the cuts above stop applying.
    ! grep --quiet --regexp '-o default' --regexp '--condition' $out/share/bash-completion/completions/tupids.bash $out/share/fish/vendor_completions.d/tupids.fish
  ''
