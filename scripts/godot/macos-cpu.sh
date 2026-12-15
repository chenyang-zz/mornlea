#!/usr/bin/env bash
# Launch a local CPU window with the release bridge, leaving the editor install alone.
set -euo pipefail

[[ "$(uname -s)" == Darwin ]] || { printf 'This launcher requires macOS.\n' >&2; exit 1; }
script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
project="${script_dir}/../../apps/mornlea-godot"
godot="$("${script_dir}/godot.sh" --print-path)"
bridge="addons/mornlea_bridge/bin/macos-universal"
library="libmornlea_godot.dylib"
if [[ ! -f "${project}/${bridge}/release/${library}" ||
      ! -f "${project}/addons/py4godot/python.gdextension" ||
      ! -s "${project}/.godot/extension_list.cfg" ]]; then
  printf 'Prepare the Python runtime and release bridge and import the Godot project before launching.\n' >&2
  exit 1
fi

work="$(mktemp -d "${TMPDIR:-/tmp}/mornlea-cpu.XXXXXXXX")"
trap 'rm -rf -- "${work}"' EXIT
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
