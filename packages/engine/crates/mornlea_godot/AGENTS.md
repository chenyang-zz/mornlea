# Godot Rust adapter

This extension owns Godot resource lifetimes and copies checked semantic values into Godot. The Rust producer uses `mornlea_client_core`. The separately selectable Go pilot owns its own FFI path. Keep server and storage dependencies confined to tests and examples.

- `src/bridge.rs` registers Godot methods and owns Variant conversion and panic containment. Enforce depth, record, and byte budgets before allocating nested values. Check complete frames before replacing the last owned copy.
- `src/client_core.rs` owns the Rust `CoreArena` and the pilot entry points. A token identifies a slot and generation. Retire the slot only after endpoint close succeeds. A failed close preserves the token for retry.
- `src/feature_negotiation.rs` checks explicit producer capabilities. Rust mode does not load the Go pilot library. Native qualification probes in `src/qualification.rs` require the `runtime-qualification` feature.
- `src/terrain_bridge.rs`, `src/terrain_resources.rs`, and `src/mesh_worker.rs` own preparation handoff, bounded Godot resources, and worker retirement. Server state, wire decoding, prediction, and CPU preparation policy stay in their respective owners.

From `packages/engine`, run `cargo test -p mornlea_godot --locked`. The `rust_server_integration` test target uses actual Memory and TCP providers. Native marshalling and process lifetime are exercised separately by the [Godot smoke script](../../../../scripts/godot/smoke.sh). See the [Godot spec](../../../../openspec/specs/godot-client-pilot/spec.md).
