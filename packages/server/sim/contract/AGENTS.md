# Simulation contracts

`contract` defines value-only DTOs exchanged across authoritative simulation packages. It owns no state or gameplay logic.

- Do not expose mutable world references. Treat DTOs and their slices as immutable after a successful goroutine send.
- Depend only on shared domain value packages. Do not depend on simulation owners, server orchestration, or client packages.

## Focused checks

`go test ./packages/server/sim/contract -race -count=1`.
