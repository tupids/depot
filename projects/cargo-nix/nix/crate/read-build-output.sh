readBuildOutput() {
	local file=$1 own=$2 line key value word
	while IFS= read -r line; do
		case "$line" in
		cargo::*) line=${line#cargo::} ;;
		cargo:*) line=${line#cargo:} ;;
		*) continue ;;
		esac

		key=${line%%=*}
		value=${line#*=}
		if [[ $key == rustc-link-search ]]; then
			rustcArgs+=(-L "$value")
		fi

		if [[ $own != 1 ]]; then
			continue
		fi

		case "$key" in
		rustc-link-lib)
			if [[ $linkKind != doc ]]; then
				rustcArgs+=(-l "$value")
			fi
			;;
		rustc-cfg) rustcArgs+=(--cfg "$value") ;;
		rustc-check-cfg) rustcArgs+=(--check-cfg "$value") ;;
		rustc-env) export "$value" ;;
		rustc-flags)
			if [[ $linkKind != doc ]]; then
				for word in $value; do
					rustcArgs+=("$word")
				done
			fi
			;;
		rustc-link-arg)
			if [[ $linkKind != rlib && $linkKind != doc ]]; then
				rustcArgs+=(-C "link-arg=$value")
			fi
			;;
		rustc-cdylib-link-arg)
			if [[ $linkKind == cdylib ]]; then
				rustcArgs+=(-C "link-arg=$value")
			fi
			;;
		rustc-link-arg-bins | rustc-link-arg-tests | rustc-link-arg-benches | rustc-link-arg-examples)
			if [[ $key == "rustc-link-arg-${linkKind}s" || $key == "rustc-link-arg-${linkKind}es" ]]; then
				rustcArgs+=(-C "link-arg=$value")
			fi
			;;
		rustc-link-arg-bin)
			if [[ $linkKind == bin && ${value%%=*} == "$targetName" ]]; then
				rustcArgs+=(-C "link-arg=${value#*=}")
			fi
			;;
		error)
			echo "build script error: $value" >&2
			exit 1
			;;
		esac
	done <"$file"
}
