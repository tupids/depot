# A build script's outputs: generated code, a cfg and an environment
# variable, from what cargo tells the script.
{
  pkgs,
  lib,
  source,
  workspace,
  crossRunner,
  hostTriple,
  crossTriple,
  prints,
  ...
}: let
  # Cargo.nix is a file outside every target's directory, given to the build
  # script alone.
  split = workspace.extend {
    crates.probe.buildScript.src = source + "/Cargo.nix";
  };
  widened = workspace.extend {
    crates.probe.src = lib.fileset.unions [
      (source + "/Cargo.toml")
      (source + "/src")
      (source + "/build.rs")
      (source + "/Cargo.nix")
    ];
  };
in {
  facts = let
    holdsMarker = unit: builtins.pathExists "${unit.env.CARGO_MANIFEST_DIR}/Cargo.nix";
    splitScript = (split.crates {package = "probe";}).buildScript;
    marked = (workspace.extend {
      crates.probe.buildScript = {
        env.COMPILING = "yes";
        run.env.RUNNING = "yes";
      };
    }).crates {package = "probe";};
  in {
    "a new src reaches the build script too" =
      holdsMarker (widened.crates {package = "probe";}).buildScript;
    "buildScript reaches the compile of build.rs alone" =
      marked.buildScript.buildScriptBinary.env.COMPILING == "yes" && !(marked.buildScript.env ? COMPILING);
    "buildScript.run reaches its run alone" =
      marked.buildScript.env.RUNNING == "yes" && !(marked.buildScript.buildScriptBinary.env ? RUNNING);
    "buildScript.src reaches its compile and its run" =
      holdsMarker splitScript && holdsMarker splitScript.buildScriptBinary;
    "buildScript.src reaches no other target" =
      !(holdsMarker (split.build {package = "probe";}).bins.probe);
  };

  checks.split-sources = prints "${split.build {package = "probe";}}/bin/probe" "env from-build-script built true loud true os linux target ${hostTriple}";

  # The generated file's path in the binary leaves out the script's output.
  checks.no-script-reference = let
    crate = workspace.crates {package = "probe";};
  in
    pkgs.runCommand "no-script-reference" {disallowedReferences = [crate.buildScript];} ''
      mkdir $out
      cp ${workspace.build {package = "probe";}}/bin/probe $out/
      grep -q out-dir/generated.rs $out/probe
    '';

  checks.runs =
    prints "${workspace.build {package = "probe";}}/bin/probe"
    "env from-build-script built true loud true os linux target ${hostTriple}";

  # The script runs on this machine and is told about the target.
  crossChecks.runs = prints "${crossRunner} ${
    workspace.toolchain.cross.build {
      package = "probe";
    }
  }/bin/probe" "env from-build-script built true loud true os linux target ${crossTriple}";
}
