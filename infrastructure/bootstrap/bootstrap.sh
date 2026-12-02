# Usage: bootstrap [tofu command line]
#   bootstrap               applies
#   bootstrap state list

# The GitHub provider acts as you, an owner of the tupids org.
if ! GITHUB_TOKEN=$(gh auth token 2> /dev/null); then
	echo "Log in with \`gh auth login\` first." >&2
	exit 1
fi
export GITHUB_TOKEN

if [ $# -eq 0 ]; then
	set -- apply -input=false
fi

mkdir -p "$work/bootstrap"
cd "$work/bootstrap"
nix run "$top#infrastructure/bootstrap/tofu" -- "$@"
