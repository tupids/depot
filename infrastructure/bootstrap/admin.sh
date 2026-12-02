# What bootstrap.sh and deploy.sh both start with (default.nix).

top=$(git rev-parse --show-toplevel)
env_file=$top/infrastructure/bootstrap/.env

# OpenTofu runs in a folder that is deleted afterwards, since the state is in the bucket. The folder
# stays if OpenTofu left an errored.tfstate in it, which it does when it cannot save a state.
work=$(mktemp -d)
trap 'if [ -n "$(find "$work" -name errored.tfstate)" ]; then
  echo "OpenTofu could not save a state. It is in $work, for \`tofu state push\`." >&2
else
  rm -rf "$work"
fi' EXIT

# NUL-separated, since a value may span several lines.
export_json() {
	while IFS= read -r -d '' assignment; do
		export "${assignment?}"
	done < <(jq -j 'to_entries[] | "\(.key)=\(.value)\u0000"')
}

if [ -f "$env_file" ]; then
	set -a
	# shellcheck disable=SC1090
	source "$env_file"
	set +a
fi

if [ -z "${CLOUDFLARE_API_TOKEN:-}" ]; then
	echo "CLOUDFLARE_API_TOKEN is not set. See infrastructure/bootstrap/.env.example." >&2
	exit 1
fi

secrets=$(sops decrypt "$top/infrastructure/bootstrap/secrets/secrets.json")
export_json <<< "$secrets"

# The admin's token is their key to the state bucket too, since R2's S3 keys are a token's id and
# the SHA-256 of its value. https://developers.cloudflare.com/r2/api/tokens/
if ! token_id=$(curl -sSf -H "Authorization: Bearer $CLOUDFLARE_API_TOKEN" \
	https://api.cloudflare.com/client/v4/user/tokens/verify | jq -r .result.id); then
	echo "Cloudflare does not accept CLOUDFLARE_API_TOKEN." >&2
	exit 1
fi

export TOFU_STATE_ENDPOINT=https://$account.r2.cloudflarestorage.com
export TOFU_STATE_ACCESS_KEY_ID=$token_id
TOFU_STATE_SECRET_ACCESS_KEY=$(printf %s "$CLOUDFLARE_API_TOKEN" | sha256sum | cut -d ' ' -f 1)
export TOFU_STATE_SECRET_ACCESS_KEY
