# A weak feature, `dep?/feature`, only reaches a dependency that is on.
{
  workspace,
  prints,
  ...
}: let
  target = features:
    (workspace.resolve {
      package = "app";
      inherit features;
    }).target;
  build = features:
    workspace.build {
      package = "app";
      inherit features;
    };
in {
  facts = {
    "a weak feature does not enable its dependency" = !(target ["weak"] ? "helper-0.1.0");

    "a weak feature reaches its dependency once something enables it" =
      (target ["weak" "fast"])."helper-0.1.0" == ["extra"];
  };

  checks = {
    weak = prints "${build ["weak"]}/bin/app" "no helper";
    both = prints "${build ["weak" "fast"]}/bin/app" "helper extra true";
  };

  # Features, compared with cargo's unit graph.
  oracle = [
    {
      arguments = {
        packages = ["app"];
        features = ["weak"];
      };
    }
    {
      arguments = {
        packages = ["app"];
        features = ["weak" "fast"];
      };
    }
  ];
}
