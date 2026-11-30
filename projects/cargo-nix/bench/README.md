# Benchmarks

These time cargo-nix against the other ways to build Rust with Nix, and against plain cargo, on real
workspaces:

| Builder            | How a project uses it                                              |
| ------------------ | ------------------------------------------------------------------ |
| `cargo`            | `cargo build --release` in a dev shell, outside any derivation     |
| `cargo-nix`        | this repository's library, one derivation per rustc invocation     |
| `crane`            | [crane](https://crane.dev), dependencies first, then the workspace |
| `buildRustPackage` | nixpkgs' builder, the whole build in one derivation                |
| `naersk`           | [naersk](https://github.com/nix-community/naersk), like crane      |
| `crate2nix`        | [crate2nix](https://github.com/nix-community/crate2nix), per crate |

```sh
just bench ripgrep cargo-nix                 # every bench of one builder on one project
just bench --runs 3 ripgrep crane            # the median of three runs
just bench ripgrep cargo build-release       # one bench
just bench-generate ripgrep                  # rewrite the generated Cargo.nix files
```

Each run writes `bench/results/<time>-<project>-<builder>/`: `results.tsv` with one line per
measure, `build.log` with the output of every step after a `==>` heading, and the files each step
reported, by bench, run and step. It ends with a table of medians per bench.

## Benches

A project's `default.nix` defines its benches. Each is a list of steps, run in order on a clean copy
of the source, and every step is timed. A step either runs a bash script in the source (`src`) or
calls one of the builder's actions (`command`). ripgrep's `build-release`:

| Step                                      | Does                                                               |
| ----------------------------------------- | ------------------------------------------------------------------ |
| `cold.fetchDeps`                          | fetches everything the builds need                                 |
| `cold.instantiate`                        | evaluates the build and writes its `.drv` files, nothing built     |
| `cold.build`                              | the release build, nothing compiled yet                            |
| `top.edit`, `top.build`                   | a comment in grep-matcher, which nearly every member uses          |
| `leaf.edit`, `leaf.build`                 | a comment in the rg binary, which nothing uses                     |
| `dependency.edit`, `.fetchDeps`, `.build` | `cargo update --precise` on crossbeam-utils, which no member names |

Only `fetchDeps` uses the network. Every other action runs nix and cargo with `--offline`, so a
build that would fetch fails instead of timing a download.

## What each step reports

Every step records `seconds` and `maxRssMiB`, the peak memory of its processes. Nix's actions also
report, from nix itself:

- `eval`, `evalAllocMiB`, `evalHeapMiB`: evaluation CPU seconds and memory, from `NIX_SHOW_STATS`.
  The client evaluates and the daemon builds, so the client's CPU time is evaluation.
- `built`: the derivations the build ran, from nix's `internal-json` log.
- `cached`: the build's other derivations that compile Rust, already in the store.

Plain cargo reports its `Compiling` lines as `built`. A Nix build's own memory is not measured,
since it runs in the daemon.

A Nix build only counts as cold if none of its derivations are in the store yet, so each bench
builds with nixpkgs' rustc given a new salt. That changes the hash of every derivation that compiles
Rust, and of nothing else, so the toolchain and fetched sources stay cached. Nix builds run as many
derivations at once as the machine's `max-jobs` allows, which `results.tsv` records along with the
core count.

## Builders

The project's `builders` names a directory for each builder. Its `default.nix` takes `pkgs`,
`cargo-nix`, `crane`, `naersk` and `bench`, the helpers in [helpers.nix](helpers.nix), and gives:

- `actions`: a script for each command the benches call, or `null` for one it cannot do, as plain
  cargo cannot instantiate. A Nix builder writes its build the way its documentation shows, as a
  function of `src` and `rustc`, and passes it to `bench.nixFetchDeps`, `bench.nixInstantiate` and
  `bench.nixBuild`. Plain cargo uses `bench.shell` with the command.
- `files`, `generate`: for cargo-nix and crate2nix, the generated `Cargo.nix` copied into the
  source, and its generator, which `fetchDeps` reruns. Regenerate them with
  `just bench-generate <project>` after changing a pin.

## Differences between builders

- Builders that run cargo honour a project's `.cargo/config.toml`. cargo-nix reads it only where its
  `default.nix` sets `toolchain.cargoConfig`, and crate2nix never does.
- crate2nix compiles every crate with its own release settings, so a project's `[profile]` does not
  apply to it.
