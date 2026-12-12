# Server persistence

`persistence` owns save loading, snapshots, asynchronous writes, retries, flush, and worker lifecycle for worlds and entity records. The parent server package owns host and shutdown orchestration.

- Workers receive cloned immutable save payloads. They must not read live simulation or session state.
- Keep disk I/O off the authoritative tick. Tick-side scheduling must remain bounded and nonblocking.
- Do not import the parent server package or access its host, server, or session state.

## Focused checks

`go test ./packages/server/server/persistence -race -count=1`.
