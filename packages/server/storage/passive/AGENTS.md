# Passive mob storage

`passive` owns the passive mob file codec and stored value types. The parent storage package owns file paths and atomic replacement.

- Bound records and file size before decoding. Encode records in canonical order and reject noncanonical or malformed input.
- Keep runtime-only escape timing, birth chunk, and newborn state out of saves. Preserve the reserved zero tail in the current record layout.
- Keep the golden fixture read-only and local to this package.

## Focused checks

`go test ./packages/server/storage/passive -race -count=1`.
