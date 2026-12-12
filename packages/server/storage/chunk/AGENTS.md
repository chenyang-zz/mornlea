# Chunk storage

`chunk` owns chunk envelopes, schema migration, chunk save values, and the region record container. It depends on `region`, `storagedef`, and shared low-level packages, not on the root store or other domain codecs.

- Bound compressed and decoded payloads before allocation. Reject malformed and future schemas without mutating caller state.
- Preserve read-only migration of supported legacy fixtures and deterministic current encoding. Keep chunk goldens in this package.
- A region save or compaction must leave a complete old or new file after failure. Honor cancellation and serialize `CopyTo` with writes so backups read committed contents.

## Focused checks

`go test ./packages/server/storage/chunk -race -count=1`.
