# Every folder here with a mod.nix is one of this person's projects.
{
  workspace = {};

  members = let
    entries = builtins.readDir ./.;
    folders = map (name: ./. + "/${name}") (builtins.filter (name: entries.${name} == "directory") (builtins.attrNames entries));
  in
    builtins.filter (dir: builtins.pathExists (dir + "/mod.nix")) folders;
}
