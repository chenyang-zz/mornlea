#!/usr/bin/env bash
set -euo pipefail

usage() {
	printf 'usage: doctor.sh <preflight|audit|rust|agent|godot-static|godot-runtime>\n' >&2
	exit 2
}

profile=${1:-}
[[ $# -eq 1 ]] || usage

case "$profile" in
preflight) required=(bash git node python3 uv) ;;
audit) required=(bash python3 uv) ;;
rust) required=(bash cargo cc git make python3 rustc rustup uv) ;;
agent) required=(bash python3 uv) ;;
godot-static) required=(bash make python3) ;;
godot-runtime)
  command -v uname >/dev/null 2>&1 || { printf 'missing required executable for godot-runtime: uname\n' >&2; exit 1; }
  if [[ "$(uname -s)" == Linux ]]; then
    required=(bash uname cargo cc g++ curl git make nm patch patchelf perl pgrep python3 rustc rustup shasum tar unzip uv)
  else
    required=(bash uname cargo cc clang++ codesign curl ditto git install_name_tool make nm patch perl pgrep python3 rustc rustup sandbox-exec shasum tar unzip uv xcrun)
  fi
  ;;
*) usage ;;
esac

missing=0
for executable in "${required[@]}"; do
	if ! command -v "$executable" >/dev/null 2>&1; then
		printf 'missing required executable for %s: %s\n' "$profile" "$executable" >&2
		missing=1
	fi
done
((missing == 0)) || exit 1
printf 'CI dependency profile passed: %s\n' "$profile"
