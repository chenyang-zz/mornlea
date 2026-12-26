## Planning status and prerequisites

This revision changes planning artifacts only. Runtime behavior, version identities, current producers, tracked images, and default startup do not change. The current Go server and Go pilot client-core remain transition implementations; final ownership follows the [target architecture](../../../docs/architecture-target.md). The [archived pilot design](../archive/2026-09-20-pilot-godot-client-migration/design.md) is historical evidence, not authority for new runtime ownership.

Dependencies and runtime contracts are listed in the [migration map](../godot-default-client-switch/plans/00-cross-change-dispatch.md).

Interface baseline: the [target runtime interface map](../../../docs/runtime-interface-architecture.md) assigns C2/G1 and `actors@1`/`player-view@1` to this boundary. Before independent actor producer and scene work, accept exact family schemas and bridge mapping with tested identity reuse, despawn, epoch reset and capacity failure; the logical names do not enable the pilot ABI.

## Ownership and design decisions

Rust server/domain owns entity rules and outcomes. Rust client-core owns identities, epochs, accepted ordering, confirmed events, and semantic interpolation inputs. Pure Rust `godot-rust` feature nodes in `packages/engine/crates/godot` own Godot scenes, animation, pooled instances, native resource transformations, and bounded effect application; no actor feature parses packets or simulates projectile hits.

Split independently replaceable actor, effect, and viewmodel capabilities through the catalog rather than expanding `app/`. Register complete dependency sets before enabling a family. Preserve the stable root and migration-only Bootstrap (`app/bootstrap/{bootstrap,setup_required}.gd`). Reject a single all-actor state machine in `packages/engine/crates/godot` because it recreates client-core ownership; reject enabling unsupported kinds with placeholder commands because presentation must not fabricate authority.

## Risks and migration

Pooled identities can accidentally survive reuse: include repeated despawn/reuse and reset callback tests. Animation timing may differ across producers: compare event ordering and bounded timing windows from fixed replay before human motion review. Each family stays disabled until its tests pass. A failed family rolls back independently; current Go code is only the frozen offline oracle.

### Visual evidence dependency

The visual task consumes the capture/report contract delivered by phase 2 of [production tooling](../godot-production-tooling/tasks.md), after F3. It does not wait for all tooling producer handoffs: tooling establishes the contract first, features provide parity evidence next, and each case is handed off afterward. This avoids a P8/P9/P10/P12 dependency cycle.

Evidence has three ordered layers: semantic replay, untracked candidate capture, and explicitly approved canonical handoff. Each case names its semantic class, current and candidate producer, source SHA, scenario/input identity, asset/runtime/platform identity, capture boundary, and limits. Same-producer pixel regression retains its existing thresholds; cross-producer parity requires semantic evidence and human review of declared differences. Missing, stale, empty, failed, or non-comparable required cases block handoff. A dummy headless renderer cannot provide GPU pixel evidence; GPU capture uses a qualified non-foreground, no-focus path or requires explicit manual acceptance. No renderer-specific tracked class is created.

## Dependencies

[Dependencies](plans/03-parallel-readiness.md) · [Technical details](plans/04-refined-nodes.md) · [Foundation](../archive/2026-10-08-rust-runtime-foundation-acceptance/proposal.md)

The actor source matrix in [refined decisions](plans/04-refined-nodes.md) governs supported presentation. Attack/lure/projectile-hit/task correlations absent from the accepted source cannot be synthesized as confirmed outcomes. Effects consume actual observation/cue provenance; tags require a source name.
