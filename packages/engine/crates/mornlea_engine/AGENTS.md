# Numerical engine

This crate owns windowless numerical kernels for meshing, lighting, collision, raycast, physics, world generation, fluids, and pathfinding. It operates on caller-provided data without filesystem or network I/O. Callers own gameplay rules, tick order, and authoritative state.

- Safe Rust callers use [the native contracts](src/native/AGENTS.md). Transitional Go callers use the [Go ABI bridge](../../../shared/nativeabi/).
- Keep `src/ffi.rs`, [the C header](../../include/mornlea_engine.h), the Go bridge, the ABI version, and parity tests in sync when changing an export or layout. Validate caller buffers before access. Return a status code for panics and keep caller output unchanged on failure.

From `packages/engine`, run `cargo test -p mornlea_engine --locked`. See [Go and Rust ownership](../../../../docs/notes/go-rust-division.md).
