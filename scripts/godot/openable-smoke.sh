#!/usr/bin/env bash
set -euo pipefail
# deny-network.sh enforces the platform equivalent of macOS deny network*.

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
repository_root="$(cd -- "${script_dir}/../.." && pwd -P)"
project_root="${repository_root}/apps/mornlea-godot"

if (($# != 1)) || [[ "${1:-}" != "--without-native" ]]; then
  printf 'usage: scripts/godot/openable-smoke.sh --without-native\n' >&2
  exit 2
fi

case "$(uname -s):$(uname -m)" in
  Darwin:arm64) expected_target="aarch64-apple-darwin"; platform_dir="macos-universal"; suffix="dylib" ;;
  Darwin:x86_64) expected_target="x86_64-apple-darwin"; platform_dir="macos-universal"; suffix="dylib" ;;
  Linux:x86_64) expected_target="x86_64-unknown-linux-gnu"; platform_dir="linux-x86_64"; suffix="so" ;;
  *) printf 'unsupported desktop architecture: %s-%s\n' "$(uname -s)" "$(uname -m)" >&2; exit 1 ;;
esac

temporary_root="$(mktemp -d "${TMPDIR:-/tmp}/mornlea-godot-openable.XXXXXX")"
temporary_project="${temporary_root}/project"
cleanup() {
  rm -rf -- "${temporary_root}"
}
trap cleanup EXIT

mkdir -p -- "${temporary_project}"
tar -C "${project_root}" --exclude='./.godot' --exclude='./addons/mornlea_bridge/bin' -cf - . | \
  tar -C "${temporary_project}" -xf -
mkdir -p -- "${temporary_project}/addons/mornlea_bridge"
touch "${temporary_project}/addons/mornlea_bridge/.gdignore"

bridge_library="${temporary_project}/addons/mornlea_bridge/bin/${platform_dir}/debug/libmornlea_godot.${suffix}"

materialize_bridge_placeholder() {
  mkdir -p -- "$(dirname -- "${bridge_library}")"
  touch "${bridge_library}"
}

run_bootstrap() {
  if ! output="$("${script_dir}/deny-network.sh" \
    "${script_dir}/godot.sh" --headless --path "${temporary_project}" --quit-after 2 2>&1)"; then
    printf '%s\n' "${output}" >&2
    exit 1
  fi
}

assert_output() {
  local expected="$1"
  if [[ "${output}" != *"${expected}"* ]]; then
    printf 'Godot openable smoke output is missing %q:\n%s\n' "${expected}" "${output}" >&2
    exit 1
  fi
}

assert_common_output() {
  assert_output "[mornlea-bootstrap] state=setup-required"
  assert_output "target=${expected_target}"
  assert_output "prepare=scripts/godot/build-extension.sh --target ${expected_target} --profile debug --verify"
  assert_output "host=not-loaded"
  assert_output "network=not-started"
}

run_bootstrap
assert_common_output
assert_output "missing=project-bridge-library@res://addons/mornlea_bridge/bin/${platform_dir}/debug/libmornlea_godot.${suffix}"
assert_output "mismatched=none"

materialize_bridge_placeholder
sed 's/entry_symbol = "gdext_rust_init"/entry_symbol = "wrong_bridge_entry"/' \
  "${temporary_project}/addons/mornlea_bridge/mornlea_bridge.gdextension" > "${temporary_root}/descriptor"
mv -- "${temporary_root}/descriptor" "${temporary_project}/addons/mornlea_bridge/mornlea_bridge.gdextension"
run_bootstrap
assert_common_output
assert_output "missing=none"
assert_output "mismatched=project-bridge-entry-symbol"

printf 'Godot Bootstrap reports without-native dependency and identity diagnostics without loading the host or starting network access.\n'
