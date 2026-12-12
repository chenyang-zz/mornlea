# Hostile mob storage

`hostile` owns the hostile mob file codec and stored value types. The parent storage package owns file paths and atomic replacement.

- Bound records and file size before decoding. Encode records in canonical order and reject noncanonical or malformed input.
- Keep runtime-derived paths and planning state out of saves. Preserve the stored type and error aliases exposed by the parent package.
- Keep the golden fixture read-only and local to this package.

## Focused checks

`go test ./packages/server/storage/hostile -race -count=1`.
