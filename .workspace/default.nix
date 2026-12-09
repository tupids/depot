# The workspace's evaluator. flake.nix uses `flake`, and a project's default.nix uses `standalone`.
# Every mod.nix is one flake-parts evaluation of its own. A module's outputs are its own and each
# member's under the member's folder, which gives the root flake, a workspace's flake and what another
# module sees as `workspace.<name>`.
{
  top,
  # The flake's `nixpkgs` input, which is .workspace/unset until someone overrides it.
  nixpkgs ? null,
}: let
  npins = import ./npins;

  perSystemOutputs = [
    "packages"
    "checks"
    "devShells"
    "apps"
    "buildJobs"
  ];

  collectionOutputs = [
    "nixosModules"
    "homeModules"
    "darwinModules"
    "flakeModules"
    "overlays"
    "templates"
    "nixosConfigurations"
    "homeConfigurations"
    "darwinConfigurations"
  ];

  # A module may define any flake output, for the modules that use it to read. Only these become
  # outputs of the module that has it as a member, and of the flake.
  known = perSystemOutputs ++ collectionOutputs ++ ["lib" "deploy"];

  evaluate = {
    nixpkgs,
    systems,
    # The package set every module shares, for a system.
    pkgsOf,
    # For a default.nix, the caller's `pkgs`, which every module then builds with.
    forced ? null,
  }: let
    pins = npins // {inherit nixpkgs;};
    lib = import "${nixpkgs}/lib";

    pkgsFor = lib.genAttrs systems pkgsOf;
    perSystem = f: lib.genAttrs systems (system: f pkgsFor.${system});

    flakes = import ./flakes.nix {
      inherit lib pkgsFor nixpkgs;
      inherit (pins) flake-compat;
    };

    members = (import ./members.nix {inherit lib;}).modules top;
    inherit (members) byLocation;

    parts = import "${pins.flake-parts}/lib.nix" {
      inherit lib;
      # flake-parts' `formatter` is one package per system. .workspace/module.nix declares the
      # workspace's own, which is a program and its check.
      builtinModules =
        lib.mapAttrs' (file: _: lib.nameValuePair (lib.removeSuffix ".nix" file) "${pins.flake-parts}/modules/${file}")
        (removeAttrs (builtins.readDir "${pins.flake-parts}/modules") ["formatter.nix"]);
      extraModules = {};
    };

    shared = import ./module.nix {inherit systems shells perSystemOutputs;};

    # What a module sees of the others: each dependency by its name and each member by its folder.
    workspaceOf = m:
      lib.listToAttrs (
        map (d: lib.nameValuePair (members.nameOf d) outputs.${d}) m.dependencies
        ++ map (child: lib.nameValuePair child.name outputs.${child.location}) m.children
      );

    # A module's own flake, as flake-parts gives it.
    flakeOf = lib.mapAttrs (_: m: let
      file = "${toString m.folder}/mod.nix";
      workspace = workspaceOf m;

      # The pins by name, with nixpkgs as a flake whose `legacyPackages` are the shared package
      # sets. flake-parts takes a module's default `pkgs` from there.
      inputs =
        pins
        // {inherit (flakes) nixpkgs;}
        // (m.value.inputs or (_: {})) {inherit pins flakes workspace lib;}
        // {inherit self;};

      self =
        evaluated.config.flake
        // {
          inherit inputs;
          outPath = m.folder;
        };

      evaluated =
        parts.evalFlakeModule {
          inherit inputs self;
          moduleLocation = file;
          specialArgs = {
            inherit flakes workspace;
            inherit (m) dir;
            src = srcOf m;
            mkDprint = import ./dprint.nix;
            # The `mkGitHooks` hook that formats the staged files with a formatter from `mkDprint`.
            mkDprintHook = formatter: {
              enable = true;
              name = "dprint";
              # A commit may hold no file that dprint formats, such as one of only another
              # module's files. dprint reports that as an error without this flag.
              entry = "${lib.getExe formatter} --allow-no-files";
            };
            mkGitHooks = import ./git-hooks.nix {
              gitHooks = pins.git-hooks;
              module = hooksIdOf m;
              inherit (m) dir;
              inWorkspace = members.top.location != "";
            };
          };
        } {
          imports =
            [shared (m.value.module or {})]
            ++ lib.optional (forced != null) {
              systems = lib.mkForce systems;
              perSystem._module.args.pkgs = lib.mkForce forced;
            };
        };

      imported = lib.concatMap (field: evaluated.options.${field}.files) ["workspace" "direnv" "members" "inputs" "module" "brawl"];
    in
      lib.throwIf (imported != []) "${file} loads ${toString (lib.unique imported)} with flake-parts' `imports`, which would merge that mod.nix into this one. List its folder in `members` instead."
      evaluated.config.flake)
    byLocation;

    # One name defined twice is an error when the name is used. Checking every name up front would
    # evaluate every module for any output.
    unique = where: what: sets:
      lib.zipAttrsWith (name: values:
        if builtins.length values == 1
        then builtins.head values
        else throw "${where} has ${toString (builtins.length values)} definitions of ${what}.\"${name}\", from itself, its formatter, its git hooks or its members")
      sets;

    # `where` names the module in the error.
    merge = where:
      lib.zipAttrsWith (output: values:
        if builtins.length values == 1
        then builtins.head values
        else if lib.elem output perSystemOutputs
        then lib.zipAttrsWith (system: unique where "${output}.${system}") values
        # deploy-rs keeps its machines in `deploy.nodes`.
        else if output == "deploy"
        then lib.foldl' (a: b: a // b) {} values // {nodes = unique where "deploy.nodes" (map (value: value.nodes or {}) values);}
        else unique where output values);

    # A member's outputs as its parent has them: `default` is the member's name, and anything else
    # is under it.
    rename = name: outputs: let
      prefix = lib.mapAttrs' (n:
        lib.nameValuePair (
          if name == ""
          then n
          else if n == "default"
          then name
          else "${name}/${n}"
        ));
    in
      lib.mapAttrs (
        output: value:
          if lib.elem output perSystemOutputs
          then lib.mapAttrs (_: prefix) value
          else if lib.elem output collectionOutputs
          then prefix value
          else if output == "deploy"
          then value // {nodes = prefix (value.nodes or {});}
          # A module's `lib` is one value, so it goes under its name whole.
          else if name != ""
          then {${name} = value;}
          else value
      )
      (lib.filterAttrs (output: _: lib.elem output known) outputs);

    fmtDescription = "Formats the files of this module";
    formattersOf = location: lib.filterAttrs (_: formatter: formatter != null) (flakeOf.${location}.formatter or {});
    # What a module's folder holds that is not the module's project: the other projects, which
    # only the monorepo's root has below it, and at the top of a workspace what its .workspace.toml maps in there.
    # A project keeps its own members, as its workspace does.
    outsideOf = m:
      map (child: child.path) (lib.optionals (m.location == "") m.children)
      ++ lib.optionals (m.location == members.top.location && m.location != "") [".workspace" ".modules" "flake.nix" "flake.lock"];

    # The module's project as a source, which a mod.nix gets as `src`.
    srcOf = m:
      lib.fileset.toSource {
        root = m.folder;
        fileset = lib.fileset.difference m.folder (lib.fileset.unions (map (path: lib.fileset.maybeMissing (m.folder + "/${path}")) (outsideOf m)));
      };

    # A module's name in `tupids hooks`, where the module at the top of the checkout is `.`.
    hooksIdOf = m:
      if m.name == ""
      then "."
      else m.name;
    hooksOf = location: lib.filterAttrs (_: hooks: hooks != null) (flakeOf.${location}.gitHooks or {});

    outputs = lib.mapAttrs (location: m: let
      formatters = formattersOf location;
    in
      merge "${m.dir}/mod.nix" (
        [
          (removeAttrs flakeOf.${location} ["formatter" "gitHooks"])
          {checks = lib.mapAttrs (_: hooks: {git-hooks = hooks.check;}) (lib.filterAttrs (_: hooks: hooks.check != null) (hooksOf location));}
          # A flake has one formatter per system, so a module's formatter is its `fmt` app.
          {
            apps =
              lib.mapAttrs (_: formatter: {
                fmt = {
                  type = "app";
                  program = lib.getExe formatter;
                  meta.description = fmtDescription;
                };
              })
              formatters;
          }
        ]
        ++ map (child: rename child.name outputs.${child.location}) m.children
      ))
    byLocation;

    generated = import ./generated.nix {
      inherit lib members;
      hasShell = m: lib.any (shells: shells ? default) (lib.attrValues (flakeOf.${m.location}.devShells or {}));
    };

    toolsShell = pkgs:
      pkgs.mkShell {
        packages = [
          (import ./tupids.nix {
            inherit pkgs;
            # The apps are for completion, which is too slow if it has to ask nix.
            modules =
              map (m: let
                inherit (pkgs.stdenv.hostPlatform) system;
              in {
                inherit (m) name dir;
                hooks = hooksOf m.location ? ${system};
                apps =
                  lib.mapAttrs (_: app: app.meta.description or "") (flakeOf.${m.location}.apps.${system} or {})
                  // lib.optionalAttrs (formattersOf m.location ? ${system}) {fmt = fmtDescription;};
              })
              members.tree;
          })
        ];
      };
    shells = perSystem toolsShell;

    # Each formatter keeps its own cache, so a module with no changed files is quick.
    formatter = system:
      pkgsFor.${system}.writeShellApplication {
        name = "fmt";
        runtimeInputs = [pkgsFor.${system}.git];
        text = ''
          top=$(git rev-parse --show-toplevel)
          ${lib.concatMapStrings (m: ''
              (cd "$top/${m.dir}" && ${lib.getExe (formattersOf m.location).${system}})
            '')
            (lib.filter (m: formattersOf m.location ? ${system}) members.tree)}
        '';
      };

    # The git hook that `tupids hooks` writes builds this and runs it before a commit.
    # It runs the hooks of the modules that the checkout's git config turns on. `modules` is the
    # list to choose from, where the module at the top of the checkout is `.`.
    preCommit = pkgs: let
      inherit (pkgs.stdenv.hostPlatform) system;
      hooked = lib.filter (m: hooksOf m.location ? ${system}) members.tree;
    in
      pkgs.writeShellScript "pre-commit" ''
        set -uo pipefail
        on=$'\n'$(git config --get-all tupids.hooks)$'\n'
        top=$(git rev-parse --show-toplevel)
        # git names the index it commits from in this variable, as a path from the top of the
        # checkout. The hooks run in the modules' folders, where that path would not be found.
        if [ -n "''${GIT_INDEX_FILE-}" ]; then
          GIT_INDEX_FILE=$(realpath "$GIT_INDEX_FILE")
          export GIT_INDEX_FILE
        fi
        status=0
        ${lib.concatMapStrings (m: ''
            if [[ $on == *$'\n'${lib.escapeShellArg (hooksIdOf m)}$'\n'* ]]; then
              cd "$top/${m.dir}"
              # The module gets the staged files of its project, which are the files of its `src`.
              mapfile -d "" files < <(git diff --cached --name-only --diff-filter=ACMR --relative -z -- . ${lib.escapeShellArgs (map (path: ":(exclude)${path}") (outsideOf m))})
              [ "''${#files[@]}" -eq 0 ] || ${lib.getExe (hooksOf m.location).${system}.program} "''${files[@]}" || status=1
            fi
          '')
          hooked}
        exit $status
      ''
      // {modules = map hooksIdOf hooked;};

    # The module that turns rules into a plan. The monorepo has it as a member, and a workspace has
    # it when its project is that module or depends on it.
    brawl = lib.findFirst (m: m.name == "brawl") null (lib.attrValues byLocation);

    # What brawl reads: the `brawl` rules of every module as plain data, for one system.
    brawlPlan = system: let
      # A module's outputs as its rules read them, with `packages.<name>` for this system.
      view = lib.mapAttrs (output: value:
        if lib.elem output perSystemOutputs
        then value.${system} or {}
        else value);

      project = m: {
        module =
          view outputs.${m.location}
          // {
            inputs = pins;
            # The folder `git ws clone` takes, for a step that checks the project out.
            workspace = m.location;
          };
        rules = args: {brawl = (m.value.brawl or (_: {})) (args // {workspace = lib.mapAttrs (_: view) (workspaceOf m);});};
      };

      engine = view outputs.${brawl.location};
    in
      engine.lib.plan {
        brawl = engine;
        # A workspace has no monorepo root, so the secrets the root declares are not there.
        root =
          if byLocation ? ""
          then project byLocation.""
          else {
            module = {};
            rules = _: {brawl = {};};
          };
        projects = lib.listToAttrs (map (m: lib.nameValuePair m.name (project m)) (lib.filter (m: m.location != "" && m.value ? brawl) (lib.attrValues byLocation)));
      };

    flakeSchemas = (import "${pins.flake-schemas}/flake.nix").outputs {self = flakeSchemas;};

    topOutputs = outputs.${members.top.location};
    merged = merge "the flake" (
      [
        {
          checks = perSystem (pkgs: {workspace = generated.check pkgs;});
          buildJobs = perSystem (_: {});
        }
        (rename "" topOutputs)
      ]
      # A workspace is also its project's own flake, so the project's outputs are there under its name
      # as in the monorepo, and unprefixed as well.
      ++ lib.optional (members.top.location != "") (rename members.top.name topOutputs)
    );
  in {
    inherit lib;
    outputs = topOutputs;

    flake =
      merged
      // {
        # The tools shell is the default one for a workspace of a project without a dev shell.
        devShells = lib.genAttrs systems (system: {default = shells.${system};} // merged.devShells.${system} or {});
        formatter = lib.genAttrs systems formatter;
        # What the `tupids` command builds when it runs. A copy kept in the dev shell would be as
        # old as the shell, and a repair from before a change to a mod.nix would undo it. They have
        # an output of their own because reading one in `checks` works out every module's checks,
        # which took three seconds before each commit.
        tupids = perSystem (pkgs: {
          repair = generated.repair pkgs;
          hooks = preCommit pkgs;
        });
        # Determinate Nix reads these for `nix flake show` and `nix flake check`. A flake's own
        # `schemas` replace the defaults, so the defaults are kept and `buildJobs` and `lib` are
        # added. Build jobs are not flake checks, so `nix flake check` does not build them.
        schemas =
          flakeSchemas.exportedSchemas
          // {
            buildJobs = {
              version = 1;
              doc = "The `buildJobs` flake output holds derivations that CI builds.";
              inventory = flakeSchemas.lib.derivationsInventory "build job" false;
            };
            # In the monorepo each entry is a module's library. In a workspace the top module's library
            # is there unprefixed too, so its functions are entries as well.
            lib = {
              version = 1;
              doc = "The `lib` flake output holds each module's library under the module's name.";
              inventory = output:
                flakeSchemas.lib.mkChildren (lib.mapAttrs (_: value: {
                    what =
                      if lib.isFunction value
                      then "library function"
                      else "library";
                  })
                  output);
            };
          };
      }
      // lib.optionalAttrs (brawl != null) {brawl = lib.genAttrs systems brawlPlan;};
  };

  unset = nixpkgs == null || builtins.pathExists "${nixpkgs}/npins-unset";
in {
  flake = let
    source =
      if unset
      then npins.nixpkgs
      else nixpkgs;
  in
    (evaluate {
      nixpkgs = source;
      systems = ["x86_64-linux" "aarch64-linux"];
      pkgsOf = system: import source {inherit system;};
    }).flake;

  # For people outside the workspace who do not use flakes: the project at `top` for one system,
  # with only what a consumer uses. Checks, dev shells, build jobs and the formatter are left out.
  standalone = {
    pkgs ? null,
    system ?
      if pkgs == null
      then builtins.currentSystem
      else pkgs.stdenv.hostPlatform.system,
  }: let
    pkgs' =
      if pkgs == null
      then import npins.nixpkgs {inherit system;}
      else pkgs;
    result = evaluate {
      # The modules build from the caller's nixpkgs, as its `pkgs` does.
      nixpkgs =
        if pkgs == null
        then npins.nixpkgs
        else {outPath = pkgs.path;};
      systems = [system];
      pkgsOf = _: pkgs';
      forced = pkgs';
    };
  in
    {packages = result.outputs.packages.${system} or {};}
    // result.lib.filterAttrs (output: _: builtins.elem output ["lib" "overlays" "nixosModules" "homeModules" "darwinModules"]) result.outputs;
}
