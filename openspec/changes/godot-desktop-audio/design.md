## Planning status and prerequisites

This revision changes planning artifacts only. Runtime behavior, version identities, current producers, tracked images, and default startup do not change. The current Go server and Go pilot client-core remain transition implementations; final ownership follows the [target architecture](../../../docs/architecture-target.md). The [archived pilot design](../archive/2026-09-20-pilot-godot-client-migration/design.md) is historical evidence, not authority for new runtime ownership.

Dependencies and runtime contracts are listed in the [migration map](../godot-default-client-switch/plans/00-cross-change-dispatch.md).

Interface baseline: the [target runtime interface map](../../../docs/runtime-interface-architecture.md) assigns C2/G1 and `audio-cues@1`/`lifecycle@1` to this boundary. Accept exact cue identity/dedup schema and logical-to-numeric registry mapping with no-device and reset tests before independent core producer and Godot audio consumer work; the pilot's symbolic requirements alone cannot activate a numeric-only family table.

## Ownership and design decisions

Rust client-core owns confirmation identities, session de-duplication, accepted input ordering, and semantic cue selection. Pure Rust `godot-rust` feature nodes in `packages/engine/crates/godot` and Godot AudioServer/Input own playback, device mapping, focus adaptation, and resource lifecycle. Device failure is presentation degradation, never a lost server outcome. The standalone companion Python Agent service (`packages/agent`) is not imported or bundled.

Use semantic event logs and a fake/no-device adapter for deterministic tests. Qualify real device behavior separately per desktop target without foreground automated game windows. Reject presentation-layer derivation of gameplay cue triggers in `packages/engine/crates/godot` because it duplicates confirmed-event logic; reject opening devices during capture because evidence must be reproducible without hardware.

## Risks and migration

Driver callbacks may arrive after teardown: generation checks and subscription accounting must prevent stale delivery. A missing device must not cause queued cues to burst later. Pin volume/resource behavior to recorded current contracts without copying old protocol version numbers from historical specs. Enable each adapter only after target qualification; disable it independently on failure. The existing Go audio implementation is an offline oracle, not an extension point.

### Visual evidence dependency

The visual task consumes the capture/report contract delivered by phase 2 of [production tooling](../godot-production-tooling/tasks.md), after F3. It does not wait for all tooling producer handoffs: tooling establishes the contract first, features provide parity evidence next, and each case is handed off afterward. This avoids a P8/P9/P10/P12 dependency cycle.

Evidence has three ordered layers: semantic replay, untracked candidate capture, and explicitly approved canonical handoff. Each case names its semantic class, current and candidate producer, source SHA, scenario/input identity, asset/runtime/platform identity, capture boundary, and limits. Same-producer pixel regression retains its existing thresholds; cross-producer parity requires semantic evidence and human review of declared differences. Missing, stale, empty, failed, or non-comparable required cases block handoff. A dummy headless renderer cannot provide GPU pixel evidence; GPU capture uses a qualified non-foreground, no-focus path or requires explicit manual acceptance. No renderer-specific tracked class is created.

## Dependencies

[Dependencies](plans/03-parallel-readiness.md) · [Technical details](plans/04-refined-nodes.md) · [Foundation](../archive/2026-10-08-rust-runtime-foundation-acceptance/proposal.md)
