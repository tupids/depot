# Usage: deploy <deployment>... [tofu apply flags]
#   deploy billing runs-on

# `nix run` eats a `--`, so a flag for tofu apply is told from a deployment by its leading dash.
deployments=()
tofu_args=()
for arg in "$@"; do
	case $arg in
		--) ;;
		-*) tofu_args+=("$arg") ;;
		*) deployments+=("$arg") ;;
	esac
done

if [ ${#deployments[@]} -eq 0 ]; then
	echo "Usage: deploy <deployment>... [tofu apply flags], e.g. deploy runs-on" >&2
	exit 1
fi

run() {
	mkdir -p "$work/$1"
	(cd "$work/$1" && nix run "$top#infrastructure/$1/$2" -- "${@:3}")
}

# Bootstrap's `environment` output is what the GitHub environment gives CI's deploy jobs.
environment=$(run bootstrap output -json environment)
export_json < <(jq 'del(.AWS_ROLE_ARN)' <<< "$environment")

# Deploy jobs get the role through GitHub's OIDC token. Here an admin of the account assumes it.
credentials=$(aws sts assume-role --role-arn "$(jq -r .AWS_ROLE_ARN <<< "$environment")" \
	--role-session-name deploy --query Credentials --output json)
unset AWS_PROFILE
AWS_ACCESS_KEY_ID=$(jq -r .AccessKeyId <<< "$credentials")
AWS_SECRET_ACCESS_KEY=$(jq -r .SecretAccessKey <<< "$credentials")
AWS_SESSION_TOKEN=$(jq -r .SessionToken <<< "$credentials")
export AWS_ACCESS_KEY_ID AWS_SECRET_ACCESS_KEY AWS_SESSION_TOKEN

for deployment in "${deployments[@]}"; do
	echo
	echo "== infrastructure/$deployment"
	run "$deployment" apply -input=false "${tofu_args[@]}"
done
