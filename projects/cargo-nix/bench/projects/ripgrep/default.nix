# ripgrep: a small dependency tree, all from crates.io, and a few members.
{toolchain, ...}: let
  # A step calling a builder's action, named `<name>.<step>`.
  cmd = step: command: name: {
    name = "${name}.${step}";
    inherit command;
  };
  build = cmd "build" "build";
  fetchDeps = cmd "fetchDeps" "fetch-deps";
  # Evaluates the build and writes its .drv files, building nothing.
  instantiate = cmd "instantiate" "instantiate";
  # A step running a bash script in the source tree, named `<name>.<step>`.
  shell = step: name: src: {
    name = "${name}.${step}";
    inherit src;
  };
  edit = shell "edit";
in {
  source = fetchGit {
    url = "https://github.com/BurntSushi/ripgrep";
    ref = "refs/tags/16.0.0";
    rev = "68069f88a80c072663be2c3405aa0fc724d6a796";
  };

  # How each builder builds the project, from the directory of its name.
  builders = {
    cargo = import ./cargo;
    cargo-nix = import ./cargo-nix;
    crane = import ./crane;
    buildRustPackage = import ./buildRustPackage;
    naersk = import ./naersk;
    crate2nix = import ./crate2nix;
  };

  # Each bench runs on a clean copy of the source, its steps in order, each
  # timed.
  benches.build-release = [
    (fetchDeps "cold")
    (instantiate "cold")
    (build "cold")
    # A member nearly every other one depends on.
    (edit "top" "echo '// edit' >> crates/matcher/src/lib.rs")
    (build "top")
    # The member nothing depends on.
    (edit "leaf" "echo '// edit' >> crates/core/main.rs")
    (build "leaf")
    # A crate no member names, three levels down through ignore and crossbeam.
    # Only a dependency change needs new sources, and Cargo.nix regenerated.
    (edit "dependency" "${toolchain.cargo}/bin/cargo update -p crossbeam-utils --precise 0.8.22")
    (fetchDeps "dependency")
    (build "dependency")
  ];
}
