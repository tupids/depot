# npins

Every dependency of the depot is pinned with [npins](https://github.com/andir/npins): nixpkgs, the
nix libraries the projects use, and sources that projects build. A pin is a source, the exact
revision of it, and its hash.

There is one set of pins for everything. Two projects that use nixpkgs or `rust-overlay` use the
same revision, and updating a pin updates it for every project in one commit.

## Using a pin

A `mod.nix` gets each pin in `inputs`, under the name it was added with:

```nix
module = {inputs, ...}: {
  perSystem = {pkgs, ...}: {
    packages.default = pkgs.callPackage "${inputs.some-source}/package.nix" {};
  };
};
```

A pin is only fetched when something that uses it is built. [`mod.nix`](mod-nix.md#inputs) shows how
to use a pin that is a flake.

## Changing pins

`tupids deps` runs npins on the depot's pins, from any folder. Everything after `deps` goes to
npins, so `tupids deps --help` is npins' help.

```sh
tupids deps show                                         # what is pinned
tupids deps add github oxalica rust-overlay -b master    # track a branch
tupids deps add github nix-community home-manager        # track the latest release
tupids deps add url https://example.com/file.wasm --name some-file
tupids deps update rust-overlay                          # move one pin forward
tupids deps update                                       # move all of them
tupids deps remove rust-overlay
```

The pins are never edited by hand.

A workspace has all of the pins, including the ones only other projects use. A pin changed in a
workspace is changed for every project once pushed, and the other projects' checks run on it in CI.

## Using your own nixpkgs

The flake's only input is `nixpkgs`, and it is there for consumers. Someone who uses a workspace as
a flake input points it at their own nixpkgs, and everything builds with theirs:

```nix
inputs.tether.inputs.nixpkgs.follows = "nixpkgs";
```

Left alone, the flake uses the pinned nixpkgs. Every other dependency is always the pinned one.

## Other lock files

A project's own lock files, such as a `Cargo.lock`, belong to the project and have nothing to do
with npins.
