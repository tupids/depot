{
  location = "projects/tether";
  workspace.imports = ["projects/cargo-nix"];

  outputs = {
    npins,
    workspace,
    pkgsFor,
    systems,
    eachSystem,
    ...
  } @ deps: let
    mkOutputs = args: import ./default.nix ({inherit npins workspace;} // args);

    # The modules and the overlay build with the `pkgs` of the machine that
    # uses them, so any system's `pkgs` gives them.
    consumer = mkOutputs {pkgs = pkgsFor.${builtins.head systems};};
  in
    {
      inherit (consumer) nixosModules homeModules overlays;
    }
    // eachSystem (perSystem: let
      context = deps // perSystem // {inherit mkOutputs consumer;} // import ./nix/dev/pkgs.nix (deps // perSystem);
      shell = import ./nix/dev/shell.nix context;
    in
      import ./nix/dev/checks.nix context
      // shell
      // {
        packages = context.tether.packages // shell.packages;
        buildJobs = {inherit (context.tether.packages) default;};
        formatter = context.tether.dprint.fmt;
      });
}
