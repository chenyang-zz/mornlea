# Rust save contracts

This crate owns versioned save records and supported migrations for chunks, regions, players, metadata, companions, and standalone mobs. Its production dependencies are `mornlea_domain` and `zstd`. The [server store](../mornlea_server/src/store/AGENTS.md) owns files, durability, revisions, and the world lease.

- `src/lib.rs` exports each family. Layouts use little-endian fixed-width fields and CRC-32C. Preserve exact magic, reserved bytes, and supported older layouts. Keep corruption and future-version errors distinct. Preserve source schema and rewrite information where callers need it.
- Validate a record and check its exact encoded length before writing into a caller buffer. Invalid records and short destinations leave the entire buffer intact. Success preserves bytes after the encoded prefix.
- `src/chunk.rs` owns the `CHNK` envelope, the zstd frame, and its `MCGC` logical chunk. `ChunkCodec` reuses bounded compression contexts and scratch. Both languages decode the same logical chunk even when their zstd blocks differ. `ChunkSave` owns the chunk key.
- `src/region.rs` selects the highest valid committed generation. Identical ties select bank A. Divergent ties and a view with no valid committed bank fail. A zero-generation bank is standby.
- `src/companion_merge.rs` implements pure v5 configuration merge and migration. Keep stored bodies, namespace and per-companion lifecycle rules distinct from runtime state. The caller supplies entropy. A rejected merge never publishes a partial aggregate.

From `packages/engine`, run `cargo test -p mornlea_storage --locked`. `storage_corpus` and `runtime_contract` exercise Go fixtures and supported migrations. See the [chunk persistence spec](../../../../openspec/specs/chunk-persistence/spec.md) and [runtime foundation spec](../../../../openspec/specs/rust-runtime-foundation/spec.md).
