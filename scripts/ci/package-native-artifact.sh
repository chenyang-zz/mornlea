#!/usr/bin/env bash
set -euo pipefail

fail() {
	printf 'native artifact packaging failed: %s\n' "$*" >&2
	exit 1
}

native_artifact_script_dir=${BASH_SOURCE[0]%/*}
[[ "$native_artifact_script_dir" != "${BASH_SOURCE[0]}" ]] || native_artifact_script_dir=.
source "$native_artifact_script_dir/native-artifact-common.sh"

require_commands() {
	local command
	for command in bash realpath shasum sort wc mktemp mkdir mv cp rm; do
		command -v "$command" >/dev/null 2>&1 || fail "missing required command: $command"
	done
}

validate_platform() {
	case "$1" in
	linux-amd64|macos-arm64|macos-x86_64) ;;
	*) fail "unsupported platform: $1" ;;
	esac
}

require_commands

platform=
sha=
root=
manifest=
while (($#)); do
	case "$1" in
	--platform|--sha|--root|--manifest)
		(($# >= 2)) || fail "missing value for $1"
		case "$1" in
		--platform) platform=$2 ;;
		--sha) sha=$2 ;;
		--root) root=$2 ;;
		--manifest) manifest=$2 ;;
		esac
		shift 2
		;;
	--)
		shift
		break
		;;
	*) fail "unexpected argument: $1" ;;
	esac
done

(($# > 0)) || fail "at least one artifact path is required"
[[ "$root" == /* ]] || fail "repository root must be absolute"
[[ -d "$root" ]] || fail "repository root is not a directory"
native_validate_sha "$sha"
validate_platform "$platform"
native_validate_relative_path "$manifest"
root_real=$(realpath "$root") || fail "cannot resolve repository root"

manifest_file="$root_real/$manifest"
manifest_dir=${manifest_file%/*}
native_reject_symlink_components "$root_real" "$manifest"
[[ -d "$manifest_dir" ]] || fail "manifest directory does not exist: $manifest_dir"
native_resolve_under_root "$root_real" "$manifest_dir" >/dev/null
[[ ! -e "$manifest_file" && ! -L "$manifest_file" || -f "$manifest_file" && ! -L "$manifest_file" ]] || fail "manifest destination is not a regular file"

artifact_paths=("$@")
# This producer owns manifest v1 serialization and rejects ambiguous inputs rather than widening that compatibility contract.
for path in "${artifact_paths[@]}"; do
	native_validate_relative_path "$path"
	native_reject_symlink_components "$root_real" "$path"
done

sorted_file=$(mktemp "$manifest_dir/.native-artifact-paths.XXXXXX") || fail "cannot create temporary path list"
temporary=
trap 'rm -f "$sorted_file" "$temporary"' EXIT
printf '%s\n' "${artifact_paths[@]}" | LC_ALL=C sort > "$sorted_file" || fail "cannot sort artifact paths"
sorted_paths=()
while IFS= read -r path || [[ -n "$path" ]]; do
	sorted_paths+=("$path")
done < "$sorted_file"

previous=
for path in "${sorted_paths[@]}"; do
	[[ "$path" != "$manifest" ]] || fail "manifest path overlaps artifact path"
	[[ "$path" != "$previous" ]] || fail "duplicate artifact path: $path"
	previous=$path
	artifact_file="$root_real/$path"
	[[ -f "$artifact_file" && ! -L "$artifact_file" ]] || fail "artifact is not a regular file: $path"
	artifact_real=$(native_resolve_under_root "$root_real" "$artifact_file")
	[[ ! -e "$manifest_file" || "$artifact_real" != "$(native_resolve_under_root "$root_real" "$manifest_file")" ]] || fail "manifest path overlaps artifact path"
done

temporary=$(mktemp "$manifest_dir/.native-artifact.XXXXXX") || fail "cannot create temporary manifest"
{
	printf 'version 1\n'
	printf 'sha %s\n' "$sha"
	printf 'platform %s\n' "$platform"
	for path in "${sorted_paths[@]}"; do
		artifact_file="$root_real/$path"
		size=$(wc -c < "$artifact_file")
		size=${size//[[:space:]]/}
		digest=$(native_sha256_file "$artifact_file") || fail "cannot hash artifact: $path"
		printf 'file %s %s %s\n' "$path" "$size" "$digest"
	done
} > "$temporary"
mv "$temporary" "$manifest_file"
rm -f "$sorted_file"
trap - EXIT
