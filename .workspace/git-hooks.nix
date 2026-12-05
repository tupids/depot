# Makes a module's `gitHooks` from hooks of git-hooks.nix (https://github.com/cachix/git-hooks.nix).
# Everything but `pkgs` is passed on to it, so `hooks.nixfmt.enable = true;` works as its docs say.
# With a `src`, which is the module's `src` argument, the hooks are a flake check too.
{
  gitHooks,
  # The module's name in `tupids hooks`, which pre-commit shows in front of each hook.
  module,
  # The module's folder from the top of the checkout.
  dir,
  # True in a workspace.
  inWorkspace,
}: {pkgs, ...} @ settings: let
  inherit (pkgs) lib;

  inherit
    (pkgs.callPackage "${gitHooks}/nix/run.nix" {
        inherit pkgs;
        tools = import "${gitHooks}/nix/call-tools.nix" pkgs;
        # `src` is used as it is. Without this it is filtered by a .gitignore, which reads it again.
        isFlakes = true;
      } (removeAttrs settings ["pkgs"]
        // {
          # Only the check reads `src`, and there is none without it.
          src = settings.src or (throw "mkGitHooks: this needs `src`");
          # statix looks through the whole folder it runs in, whatever files it is given. In a workspace
          # that folder also holds what its .workspace.toml maps in, which is not the project's.
          imports = settings.imports or [] ++ lib.optional inWorkspace {hooks.statix.settings.ignore = [".workspace" ".modules"];};
        }))
    config
    ;

  # pre-commit runs every hook at the top of the checkout, with paths from there. A module's tools
  # read their config, such as dprint.json or statix.toml, from the folder they run in. So each
  # hook is run through this, which goes to the module's folder and makes the paths start there.
  inFolder = pkgs.writeShellScript "in-folder" ''
    prefix=''${TUPIDS_HOOKS_DIR#"$PWD"}
    prefix=''${prefix#/}
    if [ -z "$prefix" ]; then
      exec "$@"
    fi

    cd "$TUPIDS_HOOKS_DIR"
    arguments=()
    for argument in "$@"; do
      arguments+=("''${argument#"$prefix/"}")
    done

    exec "''${arguments[@]}"
  '';

  # git-hooks.nix checks the settings when its own config file is read, so that is read first.
  configFile = builtins.seq config.configFile (pkgs.writeText "pre-commit-config.json" (builtins.toJSON (
    config.rawConfig
    // {
      repos = map (repo:
        repo
        // {
          hooks = map (hook:
            hook
            // {
              name = "${module}:${hook.name}";
              entry = "${inFolder} ${hook.entry}";
            })
          repo.hooks;
        })
      config.rawConfig.repos;
    }
  )));
in {
  # Runs the hooks on the files it is given, from the module's folder.
  program = pkgs.writeShellScriptBin "git-hooks" ''
    export TUPIDS_HOOKS_DIR=$PWD
    exec ${lib.getExe config.package} run --config ${configFile} --files "$@"
  '';

  # Runs the hooks on every file of `src`, which makes them a flake check. There is none for a
  # module that gives no `src`.
  check =
    if settings ? src
    then
      config.run.overrideAttrs {
        # git-hooks.nix runs the hooks with `src` as the whole repository, so a failure names its
        # files from the module's folder. Here `src` is put at the module's folder of an otherwise
        # empty repository, and the hooks run as they do at a commit. The paths of a failure are
        # then the ones of the checkout.
        buildPhase = ''
          export HOME=$(mktemp -d)
          top=$(mktemp -d)
          mkdir -p "$top/${dir}"
          cp -r . "$top/${dir}"
          cd "$top"
          git init -q
          git add .
          git -c user.name=check -c user.email=check@example.invalid commit -q -m init
          cd ${dir}
          status=0
          TUPIDS_HOOKS_DIR=$PWD ${lib.getExe config.package} run --config ${configFile} --all-files || status=$?
          git --no-pager diff --color
          mkdir $out
          exit $status
        '';
      }
    else null;
}
