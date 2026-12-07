# A workspace's options: where it is, how it builds, its toolchain, and its
# crates.
{
  lib,
  cargo-nix,
}: let
  inherit (lib) mkOption types literalExpression;
in {
  options = {
    src = mkOption {
      type = types.raw;
      description = "The workspace: the directory with its `Cargo.toml` and `Cargo.lock`, as a path or a filtered source.";
    };
    cargoNix = mkOption {
      type = types.raw;
      example = literalExpression "cargo-nix.lib.generateCargoNix";
      description = ''
        The checked-in `Cargo.nix`, written by the generator. To generate it while
        Nix evaluates instead, through import from derivation, give
        `cargo-nix.lib.generateCargoNix`, uncalled.
      '';
    };
    profile = mkOption {
      type = types.str;
      default = "release";
      description = "The cargo profile a command uses when it names none. `bench` defaults to cargo's `bench` profile.";
    };
    pipelining = mkOption {
      type = types.bool;
      default = true;
      description = "Compile each library in two steps, so dependents start from its metadata.";
    };
    remapMemberPaths = mkOption {
      type = types.bool;
      default = true;
      description = "Show members' files by workspace path, as `file!()` does under cargo. `false` keeps store paths, for a debugger.";
    };
    coverage = mkOption {
      type = types.bool;
      default = false;
      description = "Compile members instrumented in every command, so tests write coverage profiles.";
    };
    toolchain = mkOption {
      type = types.submoduleWith {
        modules = [(import ./toolchain.nix {inherit lib cargo-nix;})];
      };
      description = "The compiler and the platforms the workspace builds for.";
    };
    methods = mkOption {
      type = types.lazyAttrsOf types.raw;
      default = {};
      example = literalExpression ''
        {
          # `cargo.docJson { package = "server"; }`
          docJson = cargo: args: cargo.doc (args // { noDeps = true; json = true; });
        }
      '';
      description = ''
        More methods for the workspace, by name. Each is a function that takes the
        workspace and returns the method, so it can use the workspace's commands,
        `data` and `config`. On `cargo.toolchain.<name>` it takes that target's
        workspace. A module of a tool sets this to add its method, such as
        cargo-sync-readme2's `syncReadme`. A name the workspace already has is
        refused.
      '';
    };
    crates = mkOption {
      type = types.deferredModule;
      default = {};
      description = ''
        Changes to crates, as a module from crate key to its settings. A key is a
        crate name, which matches every version, or `name-version`. The module is
        evaluated for each platform, so it can take `pkgs`, `toolchain`, `triple`,
        `target`, `category` and `crates` as arguments. A crate's settings can
        also take `name`, its key, `base`, the crate before the module changes it,
        and, for `manifest`, `package`, its entry before any change.
      '';
    };
  };
}
