# Pathfinding

`packages/shared/pathfind` is the sole owner of Go pathfinding and may depend only on `packages/shared/core`.

- Consume immutable snapshots. Do not access live world state, perform I/O, or start goroutines.
- Do not add a Go or Rust fallback path.

## Focused checks

`go test ./packages/shared/pathfind -race -count=1`.
