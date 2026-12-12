---
doc_id: test-quickstart
doc_revision: 2026-12-12.3
language: en
counterpart: test-quickstart.zh.md
---
# Focused tests

[简体中文](test-quickstart.zh.md)

Run from the repository root. Go packages that link native libraries need `make rust` on a fresh checkout.

| Scope | Command |
| --- | --- |
| Storage | `go test -race ./packages/server/storage/...` |
| Changed Go packages and dependents | `make test-race-changed` |
| Go physics | `go test ./packages/shared/physics` |
| Rust protocol crate | `cd packages/engine && cargo test -p mornlea_protocol --locked` |
| WebView | `make frontend-check` |
| Python companion | `make companion-agent-check` |
| Go and Python integration | `make companion-agent-integration` |
| Commit formatting | `uv run --project packages/audit --locked pytest packages/audit/tests/test_commit_formatting.py` |

Select the three companion process and cross-language cases with `go test ./packages/server/server -run 'CrossLanguage|CompanionAgent.*Integration'`.

See [visual comparisons](visual-verification.md) and [local pre-commit checks](../continuous-integration.md).
