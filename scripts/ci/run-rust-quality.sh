#!/usr/bin/env bash
set -euo pipefail

[[ $# -eq 0 || ( $# -eq 1 && $1 == --persistence ) ]] || { printf 'usage: run-rust-quality.sh [--persistence]\n' >&2; exit 2; }
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)
cd "$root"
if [[ ${1:-} == --persistence ]]; then
    cd packages/engine
    exec cargo test --locked -p server --test persistence_failure
fi
(cd packages/agent && uv sync --locked)
export PATH="$root/packages/agent/.venv/bin:$PATH"
export MORNLEA_AGENT_PYTHON="$root/packages/agent/.venv/bin/python"
make rust-check
