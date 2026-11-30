# Feature resolution, as cargo does it.
{
  workspace,
  prints,
  ...
}: let
  crates = arguments: workspace.crates arguments;
  text = arguments: (crates ({package = "app";} // arguments)).transitive."text-0.1.0";
in {
  facts = {
    "a member alone gets its default features" =
      (crates {package = "text";}).features
      == [
        "default"
        "upper"
      ];

    "a member gets what another member asks of it" =
      (text {features = ["fancy"];}).features
      == [
        "default"
        "fancy"
        "upper"
      ];

    "no default features leaves the defaults out" =
      (crates {
        package = "text";
        noDefaultFeatures = true;
      }).features
      == [];

    "a crate whose features differ is built twice" =
      (text {}).lib.drvPath != (text {features = ["fancy"];}).lib.drvPath;

    "what is below that crate is built once" =
      (text {}).transitive."leaf-0.1.0".lib.drvPath
      == (text {features = ["fancy"];}).transitive."leaf-0.1.0".lib.drvPath;

    "a build leaves dev-dependency features out" = !(builtins.elem "testing" (text {}).features);

    "selecting a test brings dev-dependency features in" = builtins.elem "testing" (text {tests = true;}).features;

    "allFeatures turns on every feature of the selected package" =
      (crates {
        package = "text";
        allFeatures = true;
      }).features
      == [
        "default"
        "fancy"
        "testing"
        "upper"
      ];
  };

  checks = {
    runs = prints "${workspace.build {package = "app";}}/bin/app" "upper";
    fancy = prints "${
      workspace.build {
        package = "app";
        features = ["fancy"];
      }
    }/bin/app" "upper fancy";
    tests = workspace.test {package = "app";};
    all-features = prints "${
      workspace.build {
        package = "app";
        allFeatures = true;
      }
    }/bin/app" "upper fancy";
  };

  # Features, compared with cargo's unit graph.
  oracle = [
    {
      arguments = {
        packages = ["app"];
        allFeatures = true;
      };
    }
    {
      arguments = {
        packages = ["text"];
        allFeatures = true;
      };
    }
    {
      arguments = {
        workspace = true;
        allFeatures = true;
      };
    }
    {
      arguments = {
        packages = ["app"];
      };
    }
    {
      arguments = {
        packages = ["app"];
        tests = true;
      };
    }
    {
      arguments = {
        packages = ["app"];
        features = ["fancy"];
      };
    }
    {
      arguments = {
        packages = ["text"];
      };
    }
    {
      arguments = {
        packages = ["text"];
        features = ["fancy" "testing"];
      };
    }
    {
      arguments = {
        workspace = true;
      };
    }
    {
      arguments = {
        workspace = true;
        tests = true;
      };
    }
  ];
}
