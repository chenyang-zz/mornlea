#!/usr/bin/env bash

# Shared path and digest checks for the standalone native artifact CLIs.
# The sourcing command defines `fail` to preserve its own diagnostic prefix.

native_validate_sha() {
	[[ "$1" =~ ^([0-9a-f]{40}|[0-9a-f]{64})$ ]] || fail "invalid candidate SHA"
}

native_validate_relative_path() {
	local path=$1 component
	local -a components
	[[ -n "$path" && "$path" != /* && "$path" != */ && "$path" != *//* ]] || fail "invalid repository-relative path: $path"
	[[ ! "$path" =~ [[:space:][:cntrl:]] ]] || fail "invalid repository-relative path: $path"
	IFS=/ read -r -a components <<< "$path"
	for component in "${components[@]}"; do
		[[ -n "$component" && "$component" != . && "$component" != .. ]] || fail "invalid repository-relative path: $path"
	done
}

native_resolve_under_root() {
	local root_real=$1 path=$2 resolved
	resolved=$(realpath "$path") || fail "cannot resolve path: $path"
	case "$resolved" in
	"$root_real"|"$root_real"/*) printf '%s\n' "$resolved" ;;
	*) fail "path escapes repository root: $path" ;;
	esac
}

native_reject_symlink_components() {
	local root_real=$1 path=$2 component candidate=$1
	local -a components
	IFS=/ read -r -a components <<< "$path"
	for component in "${components[@]}"; do
		candidate="$candidate/$component"
		[[ ! -L "$candidate" ]] || fail "repository path contains symlink component: $path"
	done
}

native_sha256_file() {
	local output digest
	output=$(shasum -a 256 "$1") || return 1
	read -r digest _ <<< "$output"
	[[ "$digest" =~ ^[0-9a-f]{64}$ ]] || return 1
	printf '%s\n' "$digest"
}
