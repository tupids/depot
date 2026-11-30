# Helpers for working on cargo-nix. Run `just` to list them. The generate,
# update-targets and docs-serve recipes need the dev shell.

system := `nix eval --impure --raw --expr builtins.currentSystem`

default:
    @just --list

# Every flake check, or only the named ones, such as `just check bin-runs`.
check *names:
    #!/usr/bin/env bash
    set -euo pipefail
    if [[ -z "{{ names }}" ]]; then
        nom flake check
    else
        for name in {{ names }}; do
            nom build --no-link -L ".#checks.{{ system }}.$name"
        done
    fi

# The names of the flake checks, optionally only those containing a word.
checks word="":
    @nom eval --json .#checks.{{ system }} --apply builtins.attrNames | jq -r '.[]' | grep -F -- "{{ word }}"

# Regenerate every Cargo.nix in the repository. `just generate --check` only checks them.
generate *args:
    generate-all {{ args }}

# Rewrite nix/toolchain/targets.nix from nixpkgs' rustc.
update-targets:
    update-targets

# Build omicron's `build`, `is-current` or `deterministic` (tests/omicron/README.md).
omicron target="build":
    nom build --no-link -L --keep-going .#omicron.{{ target }}

# Time evaluating all of omicron, without building anything.
omicron-eval:
    time nix eval --raw .#omicron.build.drvPath

# Time one builder on one project, such as `just bench ripgrep cargo-nix` (bench/README.md).
bench *args:
    nix run ./bench -- {{ args }}

# Rewrite the benchmark projects' generated Cargo.nix files, all or the named ones.
bench-generate *projects:
    nix run ./bench#generate -- {{ projects }}

# Build the book and print where it is.
docs:
    nom build .#docs -o result-docs
    @echo "result-docs/index.html"

# Build the book and serve it at http://localhost:8080. Rerun after edits.
docs-serve: docs
    miniserve --index index.html result-docs

# Format every file with dprint, as `nix fmt` does.
fmt:
    nix fmt
