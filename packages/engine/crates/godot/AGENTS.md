# Godot Rust adapter

This extension owns Godot resource lifetimes, the Godot host/feature orchestration nodes (`src/host/`, `src/features/`), and copies checked semantic values from `client` into Godot. Keep server and storage dependencies confined to tests and examples.

- `src/bridge.rs` registers Godot methods and owns Variant conversion, terrain attachment, and panic containment. Enforce depth, record, and byte budgets before allocating nested values. Check complete frames before replacing the last owned copy.
- `src/rust_core.rs` owns the Rust `CoreArena`. A token identifies a slot and generation. Retire the slot only after endpoint close succeeds. A failed close preserves the token for retry.
- `src/feature_negotiation.rs` checks explicit producer capabilities. Native qualification probes in `src/qualification.rs` require the `runtime-qualification` feature.
- `src/terrain_bridge.rs`, `src/terrain_resources.rs`, and `src/mesh_worker.rs` own preparation handoff, bounded Godot resources, and worker retirement. Server state, prediction, and CPU preparation policy stay in their respective owners.

From `packages/engine`, run `cargo test -p godot@0.1.0 --locked`. The `rust_server_integration` test target uses actual Memory and TCP providers. Native marshalling and process lifetime are exercised separately by the [Godot smoke script](../../../../scripts/godot/smoke.sh). See the [Godot spec](../../../../openspec/specs/godot-client-pilot/spec.md).
