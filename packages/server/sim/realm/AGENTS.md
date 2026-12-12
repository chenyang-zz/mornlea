# Realm simulation

`realm` owns authoritative dimensions, chunk lifecycle, persistence revisions, environment state, and the single tick mutation.

- Open one `Mutation` per tick. Route block and environment writes through it, then commit once in deterministic chunk and block order.
- Keep `State` single-writer. Accept environment configuration from the caller and do not read global tunables.
- Keep dependencies below the simulation orchestration layer. Do not depend on `entity`, `runtime`, server, or client packages.

## Focused checks

`go test ./packages/server/sim/realm -race -count=1`.
