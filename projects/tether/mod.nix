{
  workspace.view = true;
  workspace.direnv = true;

  dependencies = ["projects/cargo-nix"];

  module = {
    inputs,
    workspace,
    mkDprint,
    mkDprintHook,
    mkGitHooks,
    src,
    dir,
    ...
  }: let
    build = pkgs:
      import ./nix/lib/build.nix {
        inherit pkgs src;
        inherit (inputs) rust-overlay;
        cargo-nix = workspace.cargo-nix.lib;
      };

    # The modules and the overlay build from tether's nixpkgs with the user's config, which holds
    # their acceptance of the Android SDK's licence. A `pkgs` with the overlay applied carries the
    # build as `tetherBuild`, which is reused.
    buildFor = pkgs:
      pkgs.tetherBuild or (build (
        import inputs.nixpkgs {
          inherit (pkgs.stdenv.hostPlatform) system;
          inherit (pkgs) config;
        }
      ));

    modules = import ./nix/modules {inherit buildFor;};
  in {
    flake = modules;

    perSystem = {
      pkgs,
      system,
      workspaceShell,
      ...
    }: let
      # A default.nix user's `pkgs` replaces the one below and has no `tetherBuild`.
      tetherBuild = pkgs.tetherBuild or (build pkgs);

      context =
        inputs
        // {
          inherit pkgs system workspace workspaceShell buildFor modules dir;

          tether =
            tetherBuild
            // {
              dprint = import ./nix/dev/dprint.nix {
                inherit pkgs mkDprint;
                pins = inputs;
                inherit (tetherBuild.rust-workspace) rust;
              };
            };
        };
      shell = import ./nix/dev/shell.nix context;
    in {
      # Building tetherd reads files from the Android SDK, which is unfree and has a licence to
      # accept. The dev shell, the checks and the flake's packages accept it, for the people
      # working on tether.
      _module.args.pkgs = import inputs.nixpkgs {
        inherit system;
        config = {
          allowUnfree = true;
          android_sdk.accept_license = true;
        };
        overlays = [(final: _: {tetherBuild = build final;})];
      };

      inherit (import ./nix/dev/checks.nix context) checks;
      inherit (shell) devShells;
      packages = context.tether.packages // shell.packages;
      buildJobs = {inherit (context.tether.packages) default;};
      formatter = context.tether.dprint;
      gitHooks = mkGitHooks {
        inherit pkgs src;
        hooks = {
          dprint = mkDprintHook context.tether.dprint;
          # statix.toml holds its settings.
          statix.enable = true;
          deadnix = {
            enable = true;
            # cargo-nix writes this file.
            excludes = ["Cargo\\.nix$"];
          };
          # nil reports unused bindings that deadnix misses, such as one whose name an
          # `inherit (x) name;` repeats.
          nil = {
            enable = true;
            settings.denyWarnings = true;
            excludes = ["Cargo\\.nix$"];
          };
        };
      };
    };
  };
}
