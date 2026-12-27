#!/usr/bin/env bash
# After Cargo finishes, make rust stages this worktree's libraries for cgo,
# bin/ and native packaging. Keep deployment edits off Cargo's own outputs.
set -euo pipefail

if [ $# -ne 2 ]; then
  echo "Usage: $0 <cargo_release_dir> <release_dir>" >&2
  exit 2
fi

cargo_release_dir=$1
release_dir=$2

mkdir -p "$release_dir"
for f in \
  libmornlea_engine.dylib \
  libmornlea_engine.so; do
  cargo_library=${f/libmornlea_/lib}
  if [ -f "$cargo_release_dir/$cargo_library" ]; then
    cp -f "$cargo_release_dir/$cargo_library" "$release_dir/$f"
  fi
done

# A cached dylib can carry the original build path. Resolve it through
# cgo's rpath and renew the signature invalidated by the install name change.
if [ "$(uname)" = "Darwin" ]; then
  if [ -f "$release_dir/libmornlea_engine.dylib" ]; then
    install_name_tool -id @rpath/libmornlea_engine.dylib "$release_dir/libmornlea_engine.dylib"
    codesign --force --sign - "$release_dir/libmornlea_engine.dylib"
  fi
fi
