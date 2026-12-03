{
  # Nix asks before using this cache unless the user is trusted or accept-flake-config is set.
  nixConfig = {
    extra-substituters = ["https://cache.tupids.dev"];
    extra-trusted-public-keys = ["tupids-cache:ictvPKcj2la3pJWzVugj2CgSArJN3bjyw083rKbA/L4="];
  };

  inputs.nixpkgs = {
    url = "path:./.nix/unset";
    flake = false;
  };

  outputs = inputs: let
    systems = [
      "x86_64-linux"
      "aarch64-linux"
    ];

    npins = import ./.nix/npins;
    pins =
      npins
      // {
        nixpkgs =
          if builtins.pathExists "${inputs.nixpkgs}/npins-unset"
          then npins.nixpkgs
          else inputs.nixpkgs;
      };
    lib = import "${pins.nixpkgs}/lib";

    pkgsFor = lib.genAttrs systems (system: import pins.nixpkgs {inherit system;});
    perSystem = f: lib.genAttrs systems (system: f system pkgsFor.${system});

    modules = import ./.nix/modules.nix {inherit lib;};
    checkout = modules.modules ./.;
    inherit (checkout) root exposed;
    # .nix/workspace.nix builds the same set for a default.nix that is used without this flake.
    workspace = checkout.byName;

    # Only the names of what `f` returns are read here, so no derivation is evaluated until an
    # output is used. An output only some systems give is kept.
    eachSystem = f: let
      bySystem = perSystem (system: pkgs:
        f {
          inherit system pkgs;
          workspaceShell = shells.${system};
        });
    in
      lib.genAttrs (builtins.attrNames (lib.foldl' (names: outputs: names // outputs) {} (lib.attrValues bySystem))) (
        output: lib.mapAttrs (_: outputs: outputs.${output}) (lib.filterAttrs (_: outputs: outputs ? ${output}) bySystem)
      );

    outputs = lib.mapAttrs (_: p:
      if p ? outputs
      then
        p.outputs (pins
          // {
            npins = pins;
            mkDprint = import ./.nix/dprint.nix;
            flakes = import ./.nix/flakes.nix {
              inherit lib pkgsFor;
              inherit (pins) nixpkgs flake-compat;
            };
            inherit lib workspace systems eachSystem pkgsFor;
          })
      else {})
    workspace;

    # Names and repos end up in deploy.yml's shell steps, so the asserts restrict them to plain
    # characters.
    deployments = lib.listToAttrs (lib.concatMap (p:
      lib.mapAttrsToList (n: spec: let
        name =
          if p.name == ""
          then n
          else if n == "default"
          then p.name
          else "${p.name}/${n}";
        repo = spec.dispatch.repo or "tupids/depot";
      in
        assert lib.assertMsg (builtins.match "[a-z0-9][a-z0-9/-]*" name != null) "deployment name \"${name}\" may only use a-z, 0-9, / and -";
        assert lib.assertMsg (builtins.match "[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+" repo != null) "deployment ${name} has dispatch.repo \"${repo}\", which is not owner/repo";
          lib.nameValuePair name (spec // {inherit name repo;}))
      (outputs.${p.name}.deployments or {}))
    exposed);

    builtDeployments = perSystem (_: pkgs:
      lib.mapAttrs (name: spec:
        import ./.nix/tofu.nix {
          inherit pkgs name;
          inherit (pins) terranix;
          inherit (spec) modules providers;
          extraArgs = spec.extraArgs or {};
          links = spec.links or {};
        })
      deployments);

    deploymentOutputs = {
      packages = lib.mapAttrs (_: built:
        lib.concatMapAttrs (name: d: {
          "${name}/plan" = d.plan;
          "${name}/apply" = d.apply;
          "${name}/destroy" = d.destroy;
          "${name}/show" = d.show;
          "${name}/output" = d.output;
          "${name}/tofu" = d.cli;
          "${name}/config" = d.config;
        })
        built)
      builtDeployments;
      checks = lib.mapAttrs (_: lib.concatMapAttrs (name: d: {"${name}/validate" = d.validate;})) builtDeployments;

      # deploy.yml reads this to check that a dispatch runs in the repo allowed to deploy it.
      deployments = lib.mapAttrs (_: spec: {inherit (spec) repo;}) deployments;
    };

    # `exposed` leaves out the modules linked into .workspace/, whose workspace.josh files belong to
    # other views.
    views = lib.filter (m: m ? workspace) exposed;
    # josh mounts a single file only at its own path, written `::<path>`.
    josh = m:
      lib.concatStrings (
        ["::flake.nix\n" "::flake.lock\n" "::.nix/\n"]
        ++ map (d: ".workspace/${d.name} = :/${d.location}\n") (lib.sort (a: b: a.name < b.name) m.needs)
        ++ lib.mapAttrsToList (path: source:
          if path == source
          then "::${source}\n"
          else "${path} = :/${source}\n") (m.workspace.includes or {})
      );
    # The file is read in place. Interpolating `m` would copy the module's folder to the store.
    joshFile = m: m.outPath + "/workspace.josh";
    stale = lib.filter (m: !builtins.pathExists (joshFile m) || builtins.readFile (joshFile m) != josh m) views;

    strays = lib.filter (m: !(m ? workspace) && builtins.pathExists (joshFile m)) exposed;

    # direnv applies the nearest .envrc, so only modules with their own dev shell get one. It is
    # checked here and not in the root mod.nix so that views check it too.
    envrc = ''
      # this file is generated do not modify it.
      # you can either add a `.local.envrc` which should be ignored in the vcs,
      # or a `.mod.envrc` which is an envrc specific for this project.
      source "$(git rev-parse --show-toplevel)/.nix/envrc.sh"
    '';
    hasShell = m: outputs.${m.name} ? devShells;
    envrcFile = m: m.outPath + "/.envrc";
    staleEnvrc = lib.filter (m: hasShell m && (!builtins.pathExists (envrcFile m) || builtins.readFile (envrcFile m) != envrc)) exposed;
    strayEnvrc = lib.filter (m: !(hasShell m) && builtins.pathExists (envrcFile m)) exposed;

    workspaceRepair = pkgs:
      pkgs.writeShellApplication {
        name = "workspace-repair";
        runtimeInputs = [pkgs.git];
        text = ''
          top=$(git rev-parse --show-toplevel)
          ${lib.concatMapStrings (m: ''
              install -m644 ${pkgs.writeText "workspace.josh" (josh m)} "$top/${m.dir}/workspace.josh"
            '')
            views}
          ${lib.concatMapStrings (m: ''
              rm "$top/${m.dir}/workspace.josh"
            '')
            strays}
          ${lib.concatMapStrings (m: ''
              install -m644 ${pkgs.writeText "envrc" envrc} "$top/${m.dir}/.envrc"
            '')
            staleEnvrc}
          ${lib.concatMapStrings (m: ''
              rm "$top/${m.dir}/.envrc"
            '')
            strayEnvrc}
        '';
      };

    workspaceCheck = pkgs:
      pkgs.runCommand "workspace-check" {} (
        if stale == [] && strays == [] && staleEnvrc == [] && strayEnvrc == []
        then "touch $out"
        else ''
          ${lib.optionalString (stale != []) ''
            echo "${lib.concatMapStringsSep ", " (m: "${m.dir}/workspace.josh") stale} are missing or differ from the workspace.imports in the mod.nix files." >&2
          ''}
          ${lib.optionalString (strays != []) ''
            echo "${lib.concatMapStringsSep ", " (m: "${m.dir}/workspace.josh") strays} are in modules that do not declare workspace." >&2
          ''}
          ${lib.optionalString (staleEnvrc != []) ''
            echo "${lib.concatMapStringsSep ", " (m: "${m.dir}/.envrc") staleEnvrc} are missing or differ from the one that loads .nix/envrc.sh." >&2
          ''}
          ${lib.optionalString (strayEnvrc != []) ''
            echo "${lib.concatMapStringsSep ", " (m: "${m.dir}/.envrc") strayEnvrc} are in modules without a dev shell." >&2
          ''}
          echo "Run workspace-repair in the dev shell." >&2
          exit 1
        ''
      );

    toolsShell = pkgs:
      pkgs.mkShell {
        packages = [
          pkgs.npins
          pkgs.josh
          (workspaceRepair pkgs)
        ];
        # npins looks in ./npins by default. The pins are in .nix/npins at the top of the checkout,
        # in the monorepo and in a view.
        shellHook = ''
          export NPINS_DIRECTORY="$(${pkgs.git}/bin/git rev-parse --show-toplevel)/.nix/npins"
        '';
      };
    shells = perSystem (_: toolsShell);

    # Each formatter keeps its own cache, so a module with no changed files is quick.
    formatter = system: pkgs:
      pkgs.writeShellApplication {
        name = "fmt";
        runtimeInputs = [pkgs.git];
        text = ''
          top=$(git rev-parse --show-toplevel)
          ${lib.concatMapStrings (p: ''
              (cd "$top/${p.dir}" && ${lib.getExe outputs.${p.name}.formatter.${system}})
            '')
            (lib.filter (p: outputs.${p.name} ? formatter.${system}) exposed)}
        '';
      };

    flakeSchemas = (import "${pins.flake-schemas}/flake.nix").outputs {self = flakeSchemas;};
  in
    lib.foldl' lib.recursiveUpdate {
      devShells = lib.mapAttrs (_: shell: {default = shell;}) shells;
      checks = perSystem (_: pkgs: {workspace = workspaceCheck pkgs;});
      buildJobs = perSystem (_: _: {});
      formatter = perSystem formatter;
      # Determinate Nix reads these for `nix flake show` and `nix flake check`. A flake's own
      # `schemas` replace the defaults, so the defaults are kept and `buildJobs` is added. Build jobs
      # are not flake checks, so `nix flake check` does not build them.
      schemas =
        flakeSchemas.exportedSchemas
        // {
          buildJobs = {
            version = 1;
            doc = "The `buildJobs` flake output holds derivations that CI builds.";
            inventory = flakeSchemas.lib.derivationsInventory "build job" false;
          };
        };
    } (
      [deploymentOutputs]
      ++ map (p: modules.rename p.name (removeAttrs outputs.${p.name} ["deployments"])) exposed
      # A view is also its top module's own flake, so that module's outputs are there unprefixed as
      # well, and its `devShells.default` replaces the tools shell above, which stays for a view of a
      # module without one.
      ++ lib.optional (root.name != "") (modules.rename "" (removeAttrs outputs.${root.name} ["deployments"]))
    );
}
