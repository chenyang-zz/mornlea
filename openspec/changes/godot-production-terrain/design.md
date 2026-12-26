## Planning status and prerequisites

This revision changes planning artifacts only. Runtime behavior, version identities, current producers, tracked images, and default startup do not change. The current Go server and Go pilot client-core remain transition implementations; final ownership follows the [target architecture](../../../docs/architecture-target.md). The [archived pilot design](../archive/2026-09-20-pilot-godot-client-migration/design.md) is historical evidence, not authority for new runtime ownership.

Dependencies and runtime contracts are listed in the [migration map](../godot-default-client-switch/plans/00-cross-change-dispatch.md).

Interface baseline: the [target runtime interface map](../../../docs/runtime-interface-architecture.md) assigns C2/G1 and `terrain@1` to this boundary. Before independently implementing mesh producer and Godot consumer, accept the exact terrain family schema and bridge registry mapping with validated stale/removal/capacity examples; its logical name alone is not an enabled ABI family.

## Ownership and design decisions

`engine` remains the single numerical implementation. `client_core` owns chunk interpretation, revisions, visibility, mesh scheduling, and bounded semantic publication; `packages/engine/crates/godot` validates the bridge, owns native bulk resource conversion, and implements the pure Rust `godot-rust` presentation feature nodes mounted under `features/world/` scenes to apply typed resources within declared budgets. GPU resource release remains on the Godot owner thread. No per-cell FFI or raw wire buffers cross the presentation boundary.

Reuse the stable project root and catalog. The pure-GDScript Bootstrap (`app/bootstrap/{bootstrap,setup_required}.gd`) stays a migration diagnostic until the later native-launcher cutover; this feature does not promise it as the permanent main scene. Reject a second Go or presentation-layer mesher because it duplicates numerical ownership. Reject a monolithic host terrain implementation because it prevents independent disable and teardown tests.

Define budget values and supported view-distance cases in the test fixture manifest before enabling the feature. Preserve full LOD transitions, visibility, material classes, fog/light inputs, and reset semantics. Pools have explicit capacities; a stale completion is discarded by identity, while real overflow fails visibly. Presentation nodes never invent a new revision.

## Risks and migration

Resource leaks and delayed completions can survive a reset: repeated activate/reset/deactivate tests must account for all owned resources. Different rasterization can change pixels: record differences without loosening tolerances. Roll out behind a disabled catalog entry, validate semantic parity, then enable only the approved feature profile. Disable or restore the prior producer on failure; saves are untouched.

### Visual evidence dependency

The visual task consumes the capture/report contract delivered by phase 2 of [production tooling](../godot-production-tooling/tasks.md), after F3. It does not wait for all tooling producer handoffs: tooling establishes the contract first, features provide parity evidence next, and each case is handed off afterward. This avoids a P8/P9/P10/P12 dependency cycle.

Evidence has three ordered layers: semantic replay, untracked candidate capture, and explicitly approved canonical handoff. Each case names its semantic class, current and candidate producer, source SHA, scenario/input identity, asset/runtime/platform identity, capture boundary, and limits. Same-producer pixel regression retains its existing thresholds; cross-producer parity requires semantic evidence and human review of declared differences. Missing, stale, empty, failed, or non-comparable required cases block handoff. A dummy headless renderer cannot provide GPU pixel evidence; GPU capture uses a qualified non-foreground, no-focus path or requires explicit manual acceptance. No renderer-specific tracked class is created.

## Dependencies

[Dependencies](plans/03-parallel-readiness.md) · [Technical details](plans/04-refined-nodes.md) · [Foundation](../archive/2026-10-08-rust-runtime-foundation-acceptance/proposal.md)

Section upload (64), mesh completion drain (32) and separately measured live resources are different bounds. The controller owns world-root integration, test dispatch and stable lod manifest relocation.
