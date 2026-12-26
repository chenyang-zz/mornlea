#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../.."
platform=$(scripts/ci/platform-id.sh)
case "$platform" in
    linux-amd64|macos-arm64|macos-x86_64) ;;
    *) echo "Unsupported validation platform: $platform" >&2; exit 1 ;;
esac

make ci-preflight
make ci-rust-quality
make ci-integration-server

scripts/ci/doctor.sh godot-static
make godot-project-check
scripts/godot/rollback-check.sh

if [[ -n "${MORNLEA_VALIDATION_BASE:-}" ]]; then
    base=$MORNLEA_VALIDATION_BASE
elif [[ -n "$(git status --porcelain --untracked-files=no)" ]]; then
    base=HEAD
else
    base=$(git rev-parse --verify -q HEAD^ || git hash-object -t tree /dev/null)
fi
if git diff --quiet "$base" -- Makefile apps/mornlea-godot assets/packs/pastelcraft \
    packages/audit/tests/test_godot.py packages/audit/audit \
    packages/contracts packages/engine scripts/{ci,engine,godot}; then
    exit 0
else
    result=$?
    [[ $result -eq 1 ]] || exit "$result"
fi
make godot-asset-check
if [[ "$platform" == macos-arm64 ]]; then
    scripts/ci/doctor.sh godot-runtime
    scripts/godot/fetch.sh
    make godot-build
    make godot-smoke
    scripts/godot/openable-smoke.sh --without-native
else
    echo "Godot runtime qualification requires macOS arm64 and remains unverified on $platform." >&2
fi
