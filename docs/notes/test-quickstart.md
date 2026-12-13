---
doc_id: test-quickstart
doc_revision: 2026-12-13.3
language: en
counterpart: test-quickstart.zh.md
---
# Focused tests

[简体中文](test-quickstart.zh.md)

Run these commands from the repository root. To narrow a test to one case, pass its node ID to pytest. Use `-k` within a file for related cases. For example, `uv run --project packages/audit --locked pytest packages/audit/tests/test_local_validation.py -k hook` exercises the commit hook.

| Scope | Command |
| --- | --- |
| Staged formatting and whitespace checks (no tests) | `scripts/ci/pre-commit` |
| Staged source length and module placement | `python3 scripts/ci/check-source.py` |
| Commit formatting | `uv run --project packages/audit --locked pytest packages/audit/tests/test_commit_formatting.py` |
| Go physics | `go test ./packages/shared/physics` |
| Rust protocol crate | `cd packages/engine && cargo test -p protocol --locked` |
| Storage codecs | `cargo test --manifest-path packages/engine/Cargo.toml --locked -p storage` |
| Server persistence and restore | `cargo test --manifest-path packages/engine/Cargo.toml --locked -p server --test persistence_failure` |
| Changed Go packages and dependents since a branch point | `make test-race-changed` |
| Rust server contract | `cargo test --manifest-path packages/engine/Cargo.toml --locked -p server --test server_contract` |
| Python planner | `cd packages/agent && uv run --locked pytest tests/test_planner.py` |
| Documentation links | `uv run --project packages/audit --locked pytest packages/audit/tests/test_documentation.py::test_documentation_links` |

Go packages that link native libraries need `make rust` on a fresh checkout. Select the three companion process and cross-language cases with `go test ./packages/server/server -run 'CrossLanguage|CompanionAgent.*Integration'`.

See [visual comparisons](visual-verification.md) and [local pre-commit checks](../continuous-integration.md).

## Rust worktree cache

Run `make install-rust-cache` once per user on macOS or Linux (arm64 or x86-64). It downloads [Kache 2.5.1](https://github.com/kunobi-ninja/kache/releases/tag/v2.5.1), verifies the archive's SHA-256 and installs it under `${XDG_CACHE_HOME:-$HOME/.cache}/mornlea/rust`. No global Cargo configuration or login service is installed.

Worktrees containing [the Cargo configuration](../../.cargo/config.toml) automatically reuse matching compiler outputs with `make rust` and Cargo commands run from the repository root or its subdirectories. Keep each worktree's `CARGO_TARGET_DIR` separate so parallel builds have independent locks and native libraries. An explicit `RUSTC_WRAPPER` takes precedence. Without Kache or with `KACHE_DISABLED=1`, the project wrapper runs the compiler directly.

Run `make rust-cache-stats` to check hits and disk use. The [local store](../../scripts/engine/kache.toml) has an 8 GiB eviction budget. On filesystems with copy-on-write support such as APFS, restored files can share disk blocks even when `du` counts them in each worktree. Other filesystems may need copies. The budget excludes worktree outputs. Installation leaves existing builds in place.
