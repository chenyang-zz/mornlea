#!/usr/bin/env bash
set -euo pipefail

[[ $# -eq 0 || ( $# -eq 1 && $1 == --persistence ) ]] || {
	printf 'usage: run-rust-quality.sh [--persistence]\n' >&2
	exit 2
}

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)
cd "$root"

cargo_cmd=(rustup run 1.97.1 cargo)
if [[ ${1:-} == --persistence ]]; then
	exec "${cargo_cmd[@]}" test --locked -p server --test persistence_failure
fi

(cd agent && uv sync --locked)
export PATH="$root/agent/.venv/bin:$PATH"
export MORNLEA_AGENT_PYTHON="$root/agent/.venv/bin/python"

python3 tools/check_layers.py
"${cargo_cmd[@]}" fmt --check
"${cargo_cmd[@]}" clippy --workspace --all-targets -- -D warnings
for pkg in domain engine world protocol storage client server godot@0.1.0; do
	"${cargo_cmd[@]}" test --locked -p "$pkg"
done
