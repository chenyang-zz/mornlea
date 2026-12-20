#!/usr/bin/env bash
# Launch a local CPU window with the release bridge, leaving the editor install alone.
set -euo pipefail

usage() {
  printf 'usage: %s [-- <Godot user arguments>]\n' "${0##*/}"
}

case "${1:-}" in
  --help|-h)
    usage
    exit 0
    ;;
esac

case "$(uname -s):$(uname -m)" in
  Darwin:arm64) ;;
  *)
    printf 'This launcher requires macOS Apple Silicon (Darwin-arm64).\n' >&2
    exit 1
    ;;
esac

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
project="${MORNLEA_GODOT_PROJECT_ROOT:-${script_dir}/../../apps/mornlea-godot}"
bridge="addons/mornlea_bridge/bin/macos-universal"
library="libmornlea_godot.dylib"
extension_list="${project}/.godot/extension_list.cfg"
if [[ ! -f "${project}/${bridge}/release/${library}" ||
      ! -f "${project}/addons/py4godot/python.gdextension" ||
      ! -f "${extension_list}" ]] ||
   ! grep -Fqx 'res://addons/py4godot/python.gdextension' "${extension_list}" ||
   ! grep -Fqx 'res://addons/mornlea_bridge/mornlea_bridge.gdextension' "${extension_list}"; then
  printf 'Prepare the Python runtime and release bridge and import the Godot project before launching.\n' >&2
  exit 1
fi

project="$(cd -- "${project}" && pwd -P)"
godot="$("${script_dir}/godot.sh" --print-path)"
work="$(mktemp -d "${TMPDIR:-/tmp}/mornlea-cpu.XXXXXXXX")"
trap 'rm -rf -- "${work}"' EXIT
if [[ "${work}" == *:* ]]; then
  printf 'Temporary directory path must not contain a colon for DYLD_INSERT_LIBRARIES: %s\n' "${work}" >&2
  exit 1
fi
xcrun clang -dynamiclib -framework AppKit -Wno-deprecated-declarations \
  "${script_dir}/macos-cpu.m" -o "${work}/cpu.dylib"

# The standard editor always resolves the debug slot, even outside the editor UI.
mkdir -p "${work}/project/${bridge}/debug"
cp -R "${project}"/{.godot,app,assets,catalog,config,features,platform,project.godot} "${work}/project/"
cp "${project}/addons/mornlea_bridge/"{bridge_host.py,mornlea_bridge.gdextension,mornlea_bridge.gdextension.uid} \
  "${work}/project/addons/mornlea_bridge/"
ln -s "${project}/addons/py4godot" "${work}/project/addons/py4godot"
ln -s "${project}/${bridge}/release/${library}" "${work}/project/${bridge}/debug/${library}"
DYLD_INSERT_LIBRARIES="${work}/cpu.dylib" "${godot}" --path "${work}/project" \
  --rendering-driver opengl3 --rendering-method gl_compatibility \
  --screen 0 --windowed --resolution 800x450 "$@"
