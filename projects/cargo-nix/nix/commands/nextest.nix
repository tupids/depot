# `cargo nextest run`: `test` with the nextest runner, taking the runner's
# `config` and `flags` besides `test`'s own arguments.
shared: args: let
  inherit (shared) lib;
  runners = import ../workspace/runners.nix {inherit lib;};
  own = ["config" "flags"];
in
  assert lib.assertMsg (!(args ? runner)) "cargo-nix: `nextest` always runs the tests under nextest, so it takes no `runner`. Use `test` to choose one.";
    import ./test.nix shared (removeAttrs args own
      // {
        runner = runners.nextest (lib.getAttrs (lib.filter (name: args ? ${name}) own) args);
      })
