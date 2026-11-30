# One builder's plan for a project, as JSON for bench.py: a setup script that
# makes a clean tree, and each bench's steps in order. A `src` step runs its
# bash in the tree, and a `command` step runs the builder's action of that
# name. Each step's script takes the work directory. A null script is an
# action the builder does not have.
{
  pkgs,
  # The project's default.nix.
  spec,
  # The builder's name and its default.nix, called.
  name,
  target,
}: let
  inherit (pkgs) lib;

  # A fresh copy of the source, named the same in every run so its copy in
  # the store is too, with the builder's files beside Cargo.toml, and a new
  # salt.
  setup = pkgs.writeShellScript "setup" ''
    work=$1
    rm -rf "$work/src" "$work/target"
    cp -r ${spec.source} "$work/src"
    chmod -R u+w "$work/src"
    ${lib.concatStrings (lib.mapAttrsToList (file: path: ''
        install -m644 ${path} "$work/src/${file}"
      '')
      (target.files or {}))}
    date +%s%N > "$work/salt"
  '';

  step = bench: step:
    if step ? src
    then {
      inherit (step) name;
      script = pkgs.writeShellScript step.name ''
        set -euo pipefail
        cd "$1/src"
        ${step.src}
      '';
    }
    else let
      action =
        target.actions.${step.command}
        or (throw "bench: ${name} has no `${step.command}` action, which ${bench}'s step ${step.name} calls");
    in {
      inherit (step) name;
      script =
        if action == null
        then null
        else
          pkgs.writeShellScript step.name ''
            exec ${action.script} "$1" ${step.command}
          '';
    };
in
  pkgs.writeText "plan.json" (builtins.toJSON {
    inherit setup;
    benches = lib.mapAttrs (bench: steps: map (step bench) steps) spec.benches;
  })
