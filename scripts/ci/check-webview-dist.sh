#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)
output=$(mktemp -d "$(cd "${TMPDIR:-/tmp}" && pwd -P)/mornlea-webview-dist.XXXXXX")
trap 'rm -rf -- "$output"' EXIT

cd "$root/packages/engine/crates/mornlea_client/frontend"
corepack pnpm build --outDir "$output"
diff -qr -- dist "$output"
