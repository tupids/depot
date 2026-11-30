# The options of one crate in `crates`, and of its manifest entry. A crate's
# targets are options of their own, declared from the package's manifest.
{lib}: package: let
  inherit (lib) mkOption types literalExpression;

  text = types.coercedTo (types.either types.path types.package) toString types.str;

  # Functions kept in the order they are defined, each given to a
  # derivation's own overrideAttrs.
  functions = lib.mkOptionType {
    name = "functions";
    description = "overrideAttrs functions, applied in order";
    check = value: lib.isFunction value || (lib.isList value && lib.all lib.isFunction value);
    merge = _: definitions: lib.concatMap (definition: lib.toList definition.value) definitions;
    emptyValue.value = [];
  };

  unitOptions = what: {
    env = mkOption {
      type = types.attrsOf text;
      default = {};
      description = "Variables for ${what}.";
    };
    nativeBuildInputs = mkOption {
      type = types.listOf types.raw;
      default = [];
      description = "Programs for ${what}, appended to its `nativeBuildInputs`.";
    };
    buildInputs = mkOption {
      type = types.listOf types.raw;
      default = [];
      description = "Libraries for ${what}, appended to its `buildInputs`.";
    };
    overrideAttrs = mkOption {
      type = functions;
      default = [];
      example = literalExpression "previous: { preBuild = \"…\"; }";
      description = ''
        A function given to the derivation's own `overrideAttrs`, for anything the
        other options do not cover. Every definition applies, in order.
      '';
    };
  };

  unit = what:
    mkOption {
      type = types.submodule {options = unitOptions what;};
      default = {};
      description = "Settings for ${what} only.";
    };

  # Each definition adds files, so a target's region can be widened, and
  # `lib.mkForce` replaces it.
  fileset = lib.mkOptionType {
    name = "fileset";
    description = "file set, path or cleanSourceWith source";
    check = value: lib.isPath value || lib.isAttrs value;
    merge = _: definitions:
      lib.fileset.unions (map (
          definition:
            if definition.value ? _isLibCleanSourceWith
            then lib.fileset.fromSource definition.value
            else definition.value
        )
        definitions);
  };

  compileOptions = what: {
    rustflags = mkOption {
      type = types.listOf types.str;
      default = [];
      description = "Extra rustc flags for ${what}.";
    };
    profile = mkOption {
      type = types.attrsOf types.raw;
      default = {};
      description = "Profile settings for ${what}. Setting one keeps the others.";
    };
    deps = mkOption {
      type = types.listOf types.raw;
      default = [];
      description = "What ${what} links, as `{ name; crate; }`. To remove one, set a filtered `base.deps` with `lib.mkForce`.";
    };
  };
  rustdocflags = what:
    mkOption {
      type = types.listOf types.str;
      default = [];
      description = "Extra rustdoc arguments for documenting ${what}.";
    };
  devDeps = what:
    mkOption {
      type = types.listOf types.raw;
      default = [];
      description = "What ${what} also links when compiled as a test, a bench or an example, as cargo's dev-dependencies.";
    };

  # One cargo target. A lib, bin or example can also be compiled as tests,
  # and only a lib has doctests.
  target = {
    what,
    documented ? false,
    tested ? false,
    doctested ? false,
  }:
    mkOption {
      type = types.submodule {
        options =
          {
            src = mkOption {
              type = fileset;
              description = ''
                The files ${what} is compiled from: its region of the crate's `src`.
                A definition adds files, and `lib.mkForce` replaces them.
              '';
            };
            devDeps = devDeps what;
          }
          // compileOptions what
          // unitOptions "every compile of ${what}"
          // lib.optionalAttrs documented {rustdocflags = rustdocflags what;}
          // lib.optionalAttrs tested {test = unit "${what} compiled as tests";}
          // lib.optionalAttrs doctested {doctest = unit "the compile of its doctests";};
      };
      default = {};
      description = "Settings for ${what}, on top of `default`.";
    };

  # Targets of one kind, an option for each by name.
  named = kind: description: arguments:
    mkOption {
      type = types.submodule {
        options = lib.listToAttrs (map (found:
          lib.nameValuePair found.name (target (arguments // {what = "the ${description} `${found.name}`";})))
        (lib.filter (found: found.kind == kind) package.targets));
      };
      default = {};
      description = "Its ${description}s, by name.";
    };

  # A package's entry in Cargo.nix. Its fields are what the generator writes.
  manifest = {
    options =
      {
        name = mkOption {
          type = types.str;
          readOnly = true;
          description = "The package's name, which identifies it.";
        };
        version = mkOption {
          type = types.str;
          readOnly = true;
          description = "The package's version, which identifies it.";
        };
        source = mkOption {
          type = types.raw;
          readOnly = true;
          description = "Where the package comes from, which identifies it.";
        };
        dependencies = mkOption {
          type = types.listOf types.raw;
          description = "The dependencies it declares, as Cargo.nix lists them.";
        };
        features = mkOption {
          type = types.attrsOf (types.listOf types.str);
          description = "Its features, each to what it enables.";
        };
        targets = mkOption {
          type = types.listOf types.raw;
          description = "Its cargo targets.";
        };
        lints = mkOption {
          type = types.nullOr (types.listOf types.str);
          default = null;
          description = "The rustc flags of a member's `[lints]`.";
        };
        metadata = mkOption {
          type = types.nullOr types.raw;
          default = null;
          description = "Its `[package.metadata]`, when the generator copied it.";
        };
      }
      # The fields that describe it, and its `links` and edition.
      // lib.genAttrs descriptive (field:
        mkOption {
          type = types.nullOr types.str;
          default = null;
          description = "Its `${field}`, as Cargo.nix has it.";
        });
  };
  descriptive = [
    "edition"
    "links"
    "authors"
    "description"
    "homepage"
    "repository"
    "license"
    "license_file"
    "rust_version"
    "readme"
    "default_run"
  ];
in {
  options =
    {
      manifest = mkOption {
        type = types.submodule manifest;
        description = ''
          The package's entry in Cargo.nix, changed before features are resolved.
          Its lists append and `lib.mkForce` replaces them. The `package` argument
          holds the entry before any change. Its `targets` decide which target
          options the crate has.
        '';
      };
      src = mkOption {
        type = types.raw;
        description = ''
          The crate's files. A member's are split into one region per target, and
          a source that only a build can produce is used whole by every target.
        '';
      };
      default = mkOption {
        type = types.submodule {
          options =
            compileOptions "every target"
            // unitOptions "every compile of its targets"
            // {
              rustdocflags = rustdocflags "every target";
              devDeps = devDeps "every target";
            };
        };
        default = {};
        description = "Settings every target starts from, except its build script.";
      };
      bin = named "bin" "binary" {
        documented = true;
        tested = true;
      };
      test = named "test" "integration test" {};
      bench = named "bench" "bench" {};
      example = named "example" "example" {
        documented = true;
        tested = true;
      };
    }
    // lib.optionalAttrs (lib.any (found: found.kind == "lib") package.targets) {
      lib = target {
        what = "its library";
        documented = true;
        tested = true;
        doctested = true;
      };
    }
    // lib.optionalAttrs (lib.any (found: found.kind == "custom-build") package.targets) {
      buildScript = mkOption {
        type = types.submodule {
          options =
            {
              src = mkOption {
                type = fileset;
                description = "The files its build script is compiled and run from. A definition adds files, and `lib.mkForce` replaces them.";
              };
            }
            # It is compiled with the host's flags, as every build script is.
            // removeAttrs (compileOptions "its build script") ["rustflags"]
            // unitOptions "compiling its build script"
            // {
              run = unit "running its build script, where it finds the C libraries it links";
            };
        };
        default = {};
        description = ''
          Its build script. `profile` starts from the profile's `build-override`, and
          `run` changes the derivation that runs it.
        '';
      };
    };
}
