# Player storage

`player` owns the player file codec, schema migration, and stored player values. The parent storage package owns file paths and atomic replacement.

- Reject malformed, oversized, and future-schema input before allocation. Read supported legacy formats and write only the current format.
- Preserve append-only migration layout so older fixtures remain readable. Keep versioned player fixtures in this package and do not copy them into root storage tests.
- Preserve the type aliases consumed through the parent storage package.

## Focused checks

`go test ./packages/server/storage/player -race -count=1` and `go test ./packages/server/storage -run 'PlayerStore|DiskPlayer' -race -count=1`.
