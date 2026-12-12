# Native numerical contracts

`contracts/` owns checked requests, results, errors, and operation traits for Rust callers. Implement providers through these types. Go callers use the separate C ABI in `../ffi.rs`.

- Provider modules implement individual kernels without owning authority or host state.
- `go_random.rs` provides the private Go-compatible seed permutation. `worldgen::seeded_params` validates materials supplied by the caller, which owns block IDs and dimension policy.

From `packages/engine`, run `cargo test -p mornlea_engine --test native_contract --locked`. For tree placement, run `cargo test -p mornlea_engine --lib --locked tree_blocks`.
