---
doc_id: test-quickstart
doc_revision: 2026-12-13.1
language: en
counterpart: test-quickstart.zh.md
---
# Focused tests

[简体中文](test-quickstart.zh.md)

Run `make check-changed` from the repository root. To narrow a test to one case, pass its node ID to pytest. Use `-k` within a file for related cases. For example, `uv run --project packages/audit --locked pytest packages/audit/tests/test_local_validation.py -k hook` exercises the commit hook.

| Scope | Command |
| --- | --- |
| Staged whitespace and source checks (no tests) | `scripts/ci/pre-commit` |
| Storage codecs | `cargo test --manifest-path packages/engine/Cargo.toml --locked -p storage` |
| Server persistence and restore | `cargo test --manifest-path packages/engine/Cargo.toml --locked -p server --test persistence_failure` |
| Changed Go packages and dependents since a branch point | `make test-race-changed` |
| Rust server contract | `cargo test --manifest-path packages/engine/Cargo.toml --locked -p server --test server_contract` |
| Python planner | `cd packages/agent && uv run --locked pytest tests/test_planner.py` |
| Documentation links | `uv run --project packages/audit --locked pytest packages/audit/tests/test_documentation.py::test_documentation_links` |

Go packages that link native libraries need `make rust` on a fresh checkout. Select the three companion process and cross-language cases with `go test ./packages/server/server -run 'CrossLanguage|CompanionAgent.*Integration'`.

See [visual comparisons](visual-verification.md) and [local pre-commit checks](../continuous-integration.md).
