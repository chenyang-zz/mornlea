#!/usr/bin/env bash
set -euo pipefail

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
repository_root="$(cd -- "${script_dir}/../.." && pwd -P)"
project_root="${repository_root}/godot"
source "${script_dir}/version.env"
output_dir="${repository_root}/build/godot-linux"
verify="false"
work_dir=""
previous_output=""
owner_name=".mornlea-linux-distribution"
fail() { printf 'godot export-linux: %s\n' "$*" >&2; exit 1; }
cleanup() {
  local status="$?"
  if [[ -n "${previous_output}" && ! -e "${output_dir}" ]]; then
    if ! mv -- "${previous_output}" "${output_dir}"; then
      printf 'godot export-linux: previous bundle retained at %s\n' "${previous_output}" >&2
      return 1
    fi
  fi
  if [[ -n "${work_dir}" ]]; then
    case "${work_dir}" in
      "${output_parent}/.mornlea-linux-export."*) rm -rf -- "${work_dir}" ;;
      *) printf 'godot export-linux: unexpected staging directory %s\n' "${work_dir}" >&2; return 1 ;;
    esac
  fi
  return "${status}"
}
trap cleanup EXIT
while (($#)); do
  case "$1" in
    --output) (($# >= 2)) || fail '--output requires an absolute path'; output_dir="$2"; shift 2 ;;
    --verify) verify="true"; shift ;;
    --help|-h) printf '%s\n' 'usage: tools/godot/export-linux.sh [--verify] [--output ABSOLUTE_PATH]'; exit 0 ;;
    *) fail "unsupported argument: $1" ;;
  esac
done
[[ "${output_dir}" == /* ]] || fail 'output must be an absolute path'
[[ ! -L "${output_dir}" ]] || fail 'output must not be a symbolic link'
output_parent="$(dirname -- "${output_dir}")"
mkdir -p -- "${output_parent}"
output_parent="$(cd -- "${output_parent}" && pwd -P)"
output_dir="${output_parent}/$(basename -- "${output_dir}")"
case "${output_dir}/" in
  "${repository_root}/build/"*) ;;
  /|"${repository_root}/"*) fail 'output must stay outside source directories' ;;
esac
if [[ -e "${output_dir}" ]]; then
  [[ -d "${output_dir}" ]] || fail 'output must be a directory'
  if [[ -n "$(find "${output_dir}" -mindepth 1 -maxdepth 1 -print -quit)" ]]; then
    [[ -f "${output_dir}/${owner_name}" && ! -L "${output_dir}/${owner_name}" ]] || fail "unowned nonempty output: ${output_dir}"
    [[ "$(cat "${output_dir}/${owner_name}")" == 'mornlea-linux-x86_64-v1' ]] || fail "unowned nonempty output: ${output_dir}"
  fi
fi
[[ "$(uname -s):$(uname -m)" == Linux:x86_64 ]] || fail 'Linux x86_64 host is required'
"${script_dir}/validate-project.sh"
"${script_dir}/sync-assets.sh" --check
native_root="${project_root}/addons/mornlea_bridge/bin/linux-x86_64"
for native in debug/libmornlea_godot.so release/libmornlea_godot.so; do
  [[ -f "${native_root}/${native}" && ! -L "${native_root}/${native}" ]] || fail "missing native artifact: ${native}; run make godot-build"
done
cache_root="${MORNLEA_GODOT_CACHE_DIR:-/tmp/mornlea-godot-cache}"
template_archive="${cache_root}/${GODOT_VERSION}/linux-x86_64/Godot_v${GODOT_VERSION}_export_templates.tpz"
[[ -f "${template_archive}" ]] || fail 'missing export-template cache; run tools/godot/fetch.sh --target linux-x86_64'
[[ "$(sha256sum "${template_archive}" | awk '{print $1}')" == "${GODOT_EXPORT_TEMPLATES_SHA256}" ]] || fail 'export-template checksum mismatch'
godot_binary="$("${script_dir}/godot.sh" --print-path)"
work_dir="$(mktemp -d "${output_parent}/.mornlea-linux-export.XXXXXX")"
bundle="${work_dir}/bundle"
mkdir -p -- "${bundle}" "${work_dir}/data/godot/export_templates/${GODOT_VERSION/-stable/.stable}"
unzip -oqj "${template_archive}" templates/linux_debug.x86_64 templates/linux_release.x86_64 -d "${work_dir}/data/godot/export_templates/${GODOT_VERSION/-stable/.stable}"
if ! import_output="$("${godot_binary}" --headless --path "${project_root}" --editor --quit-after 120 2>&1)"; then
  printf '%s\n' "${import_output}" >&2; fail 'headless project import failed'
fi
[[ "${import_output}" != *'ERROR:'* ]] || { printf '%s\n' "${import_output}" >&2; fail 'headless import reported an error'; }
if ! export_output="$(XDG_DATA_HOME="${work_dir}/data" "${godot_binary}" --headless --path "${project_root}" --export-release 'Mornlea Linux x86_64' "${bundle}/mornlea.x86_64" 2>&1)"; then
  printf '%s\n' "${export_output}" >&2; fail 'Linux release export failed'
fi
[[ "${export_output}" != *'ERROR:'* ]] || { printf '%s\n' "${export_output}" >&2; fail 'Linux export reported an error'; }
[[ -x "${bundle}/mornlea.x86_64" && -f "${bundle}/mornlea.pck" ]] || fail 'Linux executable or PCK is missing'
mkdir -p -- "${bundle}/addons/mornlea_bridge/bin/linux-x86_64/release"
cp -a -- "${native_root}/release/libmornlea_godot.so" "${bundle}/addons/mornlea_bridge/bin/linux-x86_64/release/"
rm -f -- "${bundle}/libmornlea_godot.so"
if [[ "${verify}" == true ]]; then
  mkdir -p -- "${work_dir}/user-data" "${work_dir}/user-cache"
  if ! run_output="$("${script_dir}/deny-network.sh" /usr/bin/env -u LD_LIBRARY_PATH -u LD_PRELOAD \
      XDG_DATA_HOME="${work_dir}/user-data" XDG_CACHE_HOME="${work_dir}/user-cache" \
      "${bundle}/mornlea.x86_64" --headless --quit-after 120 2>&1)"; then
    printf '%s\n' "${run_output}" >&2; fail 'exported production main scene failed'
  fi
  printf '%s\n' "${run_output}"
  [[ "${run_output}" != *'ERROR:'* && "${run_output}" == *'[mornlea-bootstrap] state=ready target=x86_64-unknown-linux-gnu missing=none mismatched=none'* && "${run_output}" == *'[mornlea-host] catalog={"disabled":[],"disabled_reasons":{},"errors":[],"ok":true,"order":["session","actors","chat","containers","menus","platform.desktop.lifecycle","platform.desktop.audio","platform.desktop.input","player_view","ui","world"]}'* && "${run_output}" == *'[mornlea-lifecycle] host-deinit=bridge'* ]] || fail 'exported production catalog did not activate and close cleanly'
fi
printf '%s\n' 'mornlea-linux-x86_64-v1' > "${bundle}/${owner_name}"
cat > "${bundle}/distribution.env" <<PROVENANCE
GODOT_VERSION=${GODOT_VERSION}
TARGET=x86_64-unknown-linux-gnu
NATIVE_SHA256=$(sha256sum "${native_root}/release/libmornlea_godot.so" | awk '{print $1}')
SOURCE_REVISION=$(git -C "${repository_root}" rev-parse HEAD)
SOURCE_DIRTY=$(if [[ -n "$(git -C "${repository_root}" status --porcelain)" ]]; then printf 1; else printf 0; fi)
PROVENANCE
if [[ -e "${output_dir}" ]]; then
  previous_output="${work_dir}/previous-bundle"
  mv -- "${output_dir}" "${previous_output}"
fi
mv -- "${bundle}" "${output_dir}"
printf 'Linux production catalog exported: %s/mornlea.x86_64\n' "${output_dir}"
