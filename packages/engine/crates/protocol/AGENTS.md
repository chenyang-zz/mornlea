# Rust protocol contracts

This crate owns v45 framing, packet codecs, and negotiation admission. Its production dependencies are `domain` and `zstd`. Sessions, transport I/O, routing, and the authority live outside this crate.

## Wire boundary

- `src/frame.rs` owns the canonical uvarint length and packet ID. The length excludes its own prefix and limits the body to 2 MiB. `read_frame_ref` borrows one complete frame and reports bytes consumed. Reject empty, oversized, truncated, and noncanonical frames before exposing payload.
- `src/registry.rs` dispatches on direction, state, and ID. The same ID can name different packets. Preserve the [Go v45 registry](../../../shared/network/protocol/registry.go). Keep exhaustive client and server enums and reject unknown keys. The registry's small payload cap is 64 KiB. Compressed snapshots use their own limits.
- `src/admission.rs` checks raw decoded hello and login values. Keep structural decoding separate so a structurally valid older hello reaches the version mismatch reply. Return stable typed errors.
- Validate fields, size, then destination capacity before publishing into a caller buffer. Failure leaves the destination intact. Success writes only the exact prefix. Preserve per-family error order and the original ordering of bounded batches.

## Values and snapshots

- `src/semantic.rs` converts `PlayIntent` and server observations using checked domain values. Keep transport control and routing outside semantic events. Leave session, tick, and arrival metadata to server ingress.
- Preserve raw v45 exceptions at the codec boundary. For example, `ContainerRef` keeps an `i32` dimension and accepts only the exact zero record as the absent sentinel. Check the real reference before converting it to the domain type.
- Server Play ID 0 carries an eight-byte decoded-length and compressed-length envelope followed by zstd. `src/chunk_snapshot.rs` checks both lengths and the zstd window before decompression. It checks section record bounds before allocation. Preserve the full ordered column and its compact palettes and words. `ProtocolCodec` owns reusable compression contexts. Go and Rust must decode each other's snapshots to equal values. The compressed payload bytes may differ.

From `packages/engine`, run `cargo test -p protocol --locked`. Use `--test protocol -- registry::`, `--test protocol -- snapshot::`, and `--test protocol -- corpus::` to exercise registry closure, compressed interop, and Go-produced fixtures. See the [foundation spec](../../../../openspec/specs/rust-runtime-foundation/spec.md).
