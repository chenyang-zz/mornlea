# Rust save contracts

This crate owns unversioned save records and validation for chunks, regions, players, metadata, companions, and standalone mobs. Its production dependencies are `domain` and `zstd`. The [server store](../server/src/store/AGENTS.md) owns files, durability, revisions, and the world lease.

- `src/lib.rs` exports each family. Layouts use little-endian fixed-width fields and CRC-32C. Preserve exact magic, reserved bytes and current layouts. Preserve recovery information where callers need it.
- Validate a record and check its exact encoded length before writing into a caller buffer. Invalid records and short destinations leave the entire buffer intact. Success preserves bytes after the encoded prefix.
- `src/chunk.rs` owns the `CHNK` envelope, the zstd frame, and its `MCGC` logical chunk. `ChunkCodec` reuses bounded compression contexts and scratch. `ChunkSave` owns the chunk key.
- `src/region.rs` selects the highest valid committed generation. Identical ties select bank A. Divergent ties and a view with no valid committed bank fail. A zero-generation bank is standby.
- `src/companion/merge.rs` implements pure configuration merge. Keep stored bodies, namespace and per-companion lifecycle rules distinct from runtime state. The caller supplies entropy. A rejected merge never publishes a partial aggregate.

From `packages/engine`, run `cargo test -p storage --locked`. Use current Rust records for round trips, bounded writes and corruption cases. See [Rust saves](../../../../docs/notes/compatibility.md#rust-saves).
