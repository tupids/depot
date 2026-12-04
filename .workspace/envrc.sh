# Shared by every module's .envrc, which loads it with `source` so it runs in the module's folder.
# It lives in .workspace/ because josh mirrors that folder into every view, where the monorepo root
# is absent.
top=$(git rev-parse --show-toplevel)
# .mod.envrc and .local.envrc are watched even while absent, so creating one reloads the shell.
watch_file "$top"/{flake.nix,flake.lock,.workspace/envrc.sh,.workspace/*.nix,.workspace/tupids.py,.workspace/npins/sources.json} mod.nix .mod.envrc .local.envrc

# .mod.envrc is the module's own setup, such as extra watch_file calls. .local.envrc is an untracked
# override, such as NIX_SHELL. Both run before `use flake` so that their watches count.
source_env_if_exists .mod.envrc
source_env_if_exists .local.envrc

# The dev shell is named after the module's location minus projects/ or users/. At the top of a
# checkout (the monorepo root, or a view's own module) it is the default shell.
name=$(git rev-parse --show-prefix)
name=${name%/}
name=${name#projects/}
name=${name#users/}

# NIX_SHELL picks the dev shell. The default `.` is this module's default shell and ./xyz its
# devShells.xyz, which the flake names <name>/xyz. Any other value names a shell from the top of the
# checkout, so cargo-nix is the default shell of projects/cargo-nix.
shell=${NIX_SHELL:-.}
shell=${shell%/}
case $shell in
.) shell=$name ;;
./*) shell=${name:+$name/}${shell#./} ;;
esac

use flake ".#${shell:+\"$shell\"}"
