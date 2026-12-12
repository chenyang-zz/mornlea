#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../.."
platform=$(scripts/ci/platform-id.sh)
make ci-preflight
make ci-frontend
make ci-rust-quality
case "$platform" in
    linux-amd64)
        make ci-native-linux
        make ci-linux-quality
        make ci-race-server
        make ci-race-rest
        make ci-integration-server
        ;;
    macos-arm64|macos-x86_64)
        make ci-native-macos
        make ci-verify-macos-artifact
        make build
        make vet
        make test-race
        scripts/ci/run-integration-server.sh
        make ci-integration-client
        ;;
    *) echo "Unsupported validation platform: $platform" >&2; exit 1 ;;
esac

# The asset generator links against the host libraries built above.
uv run pytest packages/audit -m native
scripts/ci/doctor.sh godot-static
make godot-project-check
scripts/godot/rollback-check.sh

# The temporary commit has the real HEAD as its parent.
base=$(git rev-parse --verify -q HEAD^ || git hash-object -t tree /dev/null)
if git diff --quiet "$base" -- Makefile go.work go.work.sum apps/mornlea-godot \
    packages/audit/tests/test_godot.py packages/audit/audit packages/client/{assets,client,cmd/mornlea-godot-assets,cmd/mornlea-godot-core,mesh,presentation,render,runtime} \
    packages/{client,server,tools}/go.{mod,sum} packages/{contracts,engine,shared} scripts/{ci,engine,godot}; then
    exit 0
else
    result=$?
    [[ $result -eq 1 ]] || exit "$result"
fi
make godot-asset-check
if [[ "$platform" == macos-arm64 ]]; then
    scripts/ci/doctor.sh godot-runtime
    scripts/godot/fetch.sh
    scripts/godot/build-python-runtime.sh --verify
    make godot-build
    make godot-python-check
    make godot-smoke
    scripts/godot/python-runtime-check.sh --exported --offline
else
    echo "Godot runtime qualification requires macOS arm64 and remains unverified on $platform." >&2
fi
