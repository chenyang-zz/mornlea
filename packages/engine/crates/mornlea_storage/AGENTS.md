# Rust save contracts

This crate owns current save records and version checks for chunks, regions, players, metadata, companions, and standalone mobs. Its production dependencies are `domain` and `zstd`. The [server store](../server/src/store/AGENTS.md) owns files, durability, revisions, and the world lease.

- `src/lib.rs` exports each family. Layouts use little-endian fixed-width fields and CRC-32C. Preserve exact magic, reserved bytes and current layouts. Reject retired schemas before decoding their payloads. Keep corruption and future-version errors distinct. Preserve recovery information where callers need it.
- Validate a record and check its exact encoded length before writing into a caller buffer. Invalid records and short destinations leave the entire buffer intact. Success preserves bytes after the encoded prefix.
- `src/chunk.rs` owns the `CHNK` envelope, the zstd frame, and its `MCGC` logical chunk. `ChunkCodec` reuses bounded compression contexts and scratch. Both languages decode the same logical chunk even when their zstd blocks differ. `ChunkSave` owns the chunk key.
- `src/region.rs` selects the highest valid committed generation. Identical ties select bank A. Divergent ties and a view with no valid committed bank fail. A zero-generation bank is standby.
- `src/companion_merge.rs` implements pure v5 configuration merge. Keep stored bodies, namespace and per-companion lifecycle rules distinct from runtime state. The caller supplies entropy. A rejected merge never publishes a partial aggregate.

From `packages/engine`, run `cargo test -p storage --locked`. `storage_corpus` and `runtime_contract` verify current Go fixtures and rejection of retired schemas. See the [chunk persistence spec](../../../../openspec/specs/chunk-persistence/spec.md) and [runtime foundation spec](../../../../openspec/specs/rust-runtime-foundation/spec.md).
