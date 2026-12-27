#!/usr/bin/env bash
set -euo pipefail

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
repository_root="$(cd -- "${script_dir}/../.." && pwd -P)"
authoritative_root="${repository_root}/apps/mornlea-godot/assets/generated"
generated_root="${MORNLEA_GODOT_GENERATED_ROOT:-${authoritative_root}}"
mode="generate"

if (($# > 1)); then
  printf 'usage: scripts/godot/sync-assets.sh [--check|--refresh-manifest]\n' >&2
  exit 2
fi
if (($# == 1)); then
  case "$1" in
    --check) mode="check" ;;
    --refresh-manifest) mode="refresh-manifest" ;;
    *)
      printf 'unsupported sync-assets argument: %s\n' "$1" >&2
      exit 2
      ;;
  esac
fi

command -v python3 >/dev/null 2>&1 || {
  printf 'python3 is required to verify or materialize generated Godot assets.\n' >&2
  exit 1
}

arguments=(
  --source "${authoritative_root}"
  --output "${generated_root}"
)
if [[ "${mode}" == "check" ]]; then
  arguments+=(--check)
elif [[ "${mode}" == "refresh-manifest" ]]; then
  arguments+=(--refresh-manifest)
fi

python3 "${script_dir}/sync_assets.py" "${arguments[@]}"

if [[ "${mode}" == "check" ]]; then
  printf 'Godot generated assets match their authoritative inputs.\n'
else
  printf 'Godot generated assets synchronized at %s\n' "${generated_root}"
fi
