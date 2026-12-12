# Server module guide

This guide covers the Go module in `packages/server/`. More specific ownership is documented in subtree guides.

## Ownership

- `sim/` owns authoritative tick rules and world-change settlement. Its `contract`, `realm`, `entity`, and `runtime` packages define the simulation seams.
- `storage/` owns save encoding, migration, recovery, and disk lifecycle.
- `server/` assembles the Host, sessions, authoritative simulation, and shutdown. `server/persistence/` owns asynchronous save workers and their lifecycle.
- `cmd/mornlea-server` is the dedicated-server entry point.

## Boundaries

- The server is the only authority for world and player state. Local Memory and remote TCP use the same login, validation, and simulation path.
- The authoritative tick must not wait on disk, network, or unbounded CPU work. Persistence runs through bounded asynchronous workers.
- Server production code must not import `packages/client`; client mirrors may be used by integration tests.
- Keep package dependencies aligned with `packages/audit/audit/dependencies.py`; do not duplicate its allowlist here.
- Only `packages/shared/nativeabi` touches the engine C ABI.

## Focused checks

- Simulation: `go test ./packages/server/sim/... -race -count=1`
- Server assembly: `go test ./packages/server/server -race -count=1`
- Storage: `go test ./packages/server/storage/... -race -count=1`
- Package boundaries: `make archcheck`
