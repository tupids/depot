# Omicron

This test ports [Omicron](https://github.com/oxidecomputer/omicron), what probably is the larget
rust monorepo currently, to use our build rules. It is sort of a nice way to check that our rules
seem to work in the broader ecosystem.

This workspace has ~200 members with source patching / replacing / git dependencies and various
other things.

Its not included in our regular checks because building its dependencies takes a very long time. Nix
caches this and so in the future I might add it to the regular checks. For now you can build it via
`just`

| Command                      | Does                                         |
| ---------------------------- | -------------------------------------------- |
| `just omicron check`         | `cargo check --release --workspace`          |
| `just omicron build`         | `cargo build --release --workspace`          |
| `just omicron clippy`        | `cargo clippy --release --workspace`         |
| `just omicron is-current`    | ensures the Cargo.nix is up-to-date.         |
| `just omicron deterministic` | checks if all members are deterministic      |
| `just omicron-eval`          | times how long it takes to eval the nix drv. |

---

For the most part this repo was really easy to integrate our `cargo-nix` with. See
[`crates.nix`](./crates.nix) for all the overrides we needed to apply in order to get their
workspace to build.

They mainly fall into 3 categories:

- `-sys` crates needing native libraries

Rust -sys crates often like to do network requests or look up host libraries. Obviously inside the
nix builder this is not possible. So we need to declare their inputs via an override.

- accessing non rust data during build time via `include_str!` or `include_bytes!`

cargo-nix is pretty strict with which files are included in the drv by default. So accessing non
rust data is ignored during the build and most crates this is the correct default but we then need
to allow for some crates to include other data which is packaged alongside the crate.

- proc-macro non-deterministic results.

There were a few bugs in the proc-macros that were used by some crates in the repo where they would
change results after being reevaluated. So we had to patch the source tree with those fixes.
