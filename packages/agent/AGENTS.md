# Companion Agent service guide

This guide covers the independent Python service in `packages/agent/`.

## Ownership and boundaries

- `app/` owns FastAPI assembly and the `mornlea-agent` command. `harness/` owns request orchestration, domain values, model and MCP adapters, memory storage, and runtime limits. `extension-api/` exposes a thin domain API.
- The service returns candidate plans, dialogue, and memory results. The Rust server validates candidates and remains the only world writer.
- HTTP v1 and MCP v1 JSON schemas and examples live under `packages/contracts/companion-agent/`. Rust `server::agent` and Python `harness` consume these shared contract files directly rather than defining a second wire format.
- SQLite stores compact memory state and lease/fencing metadata; it does not persist plans, task queues, snapshots, or conversation history.
- Run one Uvicorn worker and one SQLite writer. Keep request concurrency, cancellation, response budgets, and memory compare-and-set semantics bounded.
- Read credentials from environment variables; never write them to configuration, logs, errors, or SQLite.

## Focused checks

- From `packages/agent`, run the affected file or case, for example `uv run --locked pytest tests/test_planner.py`.
- HTTP/MCP and process integration: `make companion-agent-integration`
