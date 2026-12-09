# brawl

A CI system whose rules are written in nix. Work in progress.

A module declares its jobs, secrets and coverage in the `brawl` field of its `mod.nix`. A job is a
graph of steps, where a step depends on another by reading its output, the way a nix build depends
on its inputs. Builds are not rules: brawl builds every check, and a build never has a secret.

The nix library here turns every module's rules into a plan of plain data, which is all brawl will
read:

```sh
nix eval --json .#brawl.x86_64-linux
```
