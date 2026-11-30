# `[package.metadata]` reaches Nix for the packages `include-metadata` in
# `[package.metadata.cargo-nix]` names.
{workspace, ...}: {
  facts = {
    "metadata is there when asked for" =
      workspace.data.packages."app-0.1.0".metadata.demo
      == {
        note = "read at evaluation time";
        ports = [80 443];
      };
    "metadata is left out for a package not asked for" = !(workspace.data.packages."helper-0.1.0" ? metadata);
  };
}
