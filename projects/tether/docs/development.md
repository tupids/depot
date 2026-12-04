# Development

Everything runs from the nix dev shell: `direnv allow`, or `nix develop` (`nix develop .#tether` in
the monorepo).

## Dev loop

```sh
just dev up web       # the page, tetherd and everything they are built from
just dev up server    # tetherd alone
just build            # the same builds, once, without watching
just clean            # removes build outputs, and keeps tetherd's dev data
```

Open the page on the `tether` port. Changes rebuild and reload by themselves. The processes and
their ports are in [nix/dev/shell.nix](../nix/dev/shell.nix). `just` lists every recipe.

Dev's tetherd keeps its data in `.cache/` and reads `.cache/config.toml`, which is yours to edit.
The settings are the flags in [crates/server/src/settings.rs](../crates/server/src/settings.rs).

## Checks

| What                | How              |
| ------------------- | ---------------- |
| Rust tests          | `just test-rust` |
| The page, in Chrome | `just test-ui`   |
| Both                | `just test`      |
| Formatting          | `just fmt`       |
| Everything, as CI   | `just check`     |

`just test-ui` needs `just dev up playwright` running, which serves the page the tests load.

The page only builds for WebAssembly, so its tests are the Playwright suite in
[crates/web/tests](../crates/web/tests). They need no tetherd and no device.

`just check` builds every check of tether, which also runs clippy, TypeScript and the lock file
checks. Run one check with `nix build .#checks.<system>.tether/<name>`.

## The Android SDK's licence

The dev shell, the checks and the flake's packages accept the Android SDK's licence. What consumers
get from [default.nix](../default.nix), and the modules and the overlay from the flake as well,
builds with the nixpkgs config of whoever uses it, so they accept it there.

## Where the build lives

Each component has a `package.nix` next to its source, which holds its packages, checks and dev
processes. [nix/lib](../nix/lib) holds what they share, and
[nix/lib/build.nix](../nix/lib/build.nix) wires the components together.

[mod.nix](../mod.nix) is tether's module in the workspace. It gives the flake the packages, the
NixOS and home-manager modules in [nix/modules](../nix/modules) and the overlay. It also sets the
`pkgs` that has the licence accepted, and takes the development side from [nix/dev](../nix/dev):
[checks.nix](../nix/dev/checks.nix) holds the checks, and [shell.nix](../nix/dev/shell.nix) the dev
shell and its processes. [default.nix](../default.nix) gives people without flakes the packages, the
modules and the overlay from that same module, for their `pkgs`.

## After changing dependencies

- **Rust:** run `just generate`, which rewrites `Cargo.nix`, the build of every crate that
  [cargo-nix](https://github.com/troymoder/cargo-nix) reads. The `tether/cargo-nix` check fails
  while it is stale.
- **`crates/web/package.json`:** run `bun install`, then update the `nodeModules` hash in
  [crates/web/package.nix](../crates/web/package.nix).
- **wasm-bindgen or stylance:** the crate in `Cargo.lock` and the CLI in nix must be the same
  version.
