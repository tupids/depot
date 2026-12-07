# Changelog

All notable changes to cargo-nix are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## Unreleased

### Added

- `cargo.semverChecks`, which runs cargo-semver-checks on the selected libraries against the same
  libraries in a baseline workspace, such as an earlier revision.
- `cargo.deny`, which runs cargo-deny on the workspace. Advisories come from the copy of RustSec's
  advisory-db pinned with cargo-nix.
- A crates.io or git package given a `src` of its own, such as another project's copy of it, fails
  to evaluate when the copy's version is not the one Cargo.lock has.
- The `rustToolchain` toolchain option and `cargo-nix.lib.rustToolchain`, which build with the
  official Rust release a `rust-toolchain.toml` names. Each derivation gets a toolchain with only
  the parts it uses, and a build that needs a component or target the file does not list fails to
  evaluate.
- The `methods` workspace option, which adds methods that are given the workspace, so a tool can
  ship a module that extends `cargo`.
- `cargo.compileEnv`, the command line and variables to compile a crate of your own against a
  package as one of its tests, with the build scripts' output applied by its `setup`.
- `test`'s `runner`, which hands the compiled test executables to a test runner.
  `cargo.runners.default` runs each executable in a derivation of its own, and
  `cargo.runners.nextest` runs them all under nextest, as `cargo.nextest` does.
- `cargo.uiTest`, which checks UI tests: Rust files that say in `//@` headers and `//~` annotations,
  as with ui_test, what rustc must report for them, each compiled against the package in a
  derivation of its own. `.expanded.rs` snapshots are kept only for files with `//@ expand`.
