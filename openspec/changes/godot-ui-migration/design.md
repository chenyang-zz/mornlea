## Planning status and prerequisites

This revision changes planning artifacts only. Runtime behavior, version identities, current producers, tracked images, and default startup do not change. The current Go server and Go pilot client-core remain transition implementations; final ownership follows the [target architecture](../../../docs/architecture-target.md). The [archived pilot design](../archive/2026-09-20-pilot-godot-client-migration/design.md) is historical evidence, not authority for new runtime ownership.

Dependencies and runtime contracts are listed in the [migration map](../godot-default-client-switch/plans/00-cross-change-dispatch.md).

Interface baseline: the [target runtime interface map](../../../docs/runtime-interface-architecture.md) assigns C2/G1 and `inventory-ui@1`/`world-ui@1` plus typed `input@1` to this boundary. Accept exact family schemas, validated intent tokens and bridge mapping before independent core producer and Godot Control consumer work; the logical names do not enable the pilot ABI.

## Ownership and design decisions

Rust client-core is the UI data owner. It publishes typed views and validates intent tokens, command order, and confirmed outcomes. Pure Rust `godot-rust` feature nodes in `packages/engine/crates/godot` map those views to Godot Control trees, focus state, and bounded event routing. Inventory/container state is never reconstructed in presentation nodes from wire bytes. Capture fixtures use the same typed views as runtime presentation.

Godot Control is selected, so there is no open WebView-versus-Control decision. Retain React/WebView only to characterize existing behavior offline and to run the previous release. Reject extending WebView because it expands a non-target product owner; reject production GDScript and embedded Python/Py4Godot because pure Rust (`godot-rust`) is the final feature language.

## Risks and migration

UI appearance can look correct while stale-token behavior is wrong: intent/view transcript parity precedes pixel review. Font/layout differences need explicit fixture review; no threshold increase is permitted. Enumerate the supported UI surfaces and actions in the fixture manifest before coding, including failure/reset/focus/resize states. Enable surfaces only after complete behavior coverage and disable them by catalog on failure.

### Visual evidence dependency

The visual task consumes the capture/report contract delivered by phase 2 of [production tooling](../godot-production-tooling/tasks.md), after F3. It does not wait for all tooling producer handoffs: tooling establishes the contract first, features provide parity evidence next, and each case is handed off afterward. This avoids a P8/P9/P10/P12 dependency cycle.

Evidence has three ordered layers: semantic replay, untracked candidate capture, and explicitly approved canonical handoff. Each case names its semantic class, current and candidate producer, source SHA, scenario/input identity, asset/runtime/platform identity, capture boundary, and limits. Same-producer pixel regression retains its existing thresholds; cross-producer parity requires semantic evidence and human review of declared differences. Missing, stale, empty, failed, or non-comparable required cases block handoff. A dummy headless renderer cannot provide GPU pixel evidence; GPU capture uses a qualified non-foreground, no-focus path or requires explicit manual acceptance. No renderer-specific tracked class is created.

## Dependencies

[Dependencies](plans/03-parallel-readiness.md) · [Technical details](plans/04-refined-nodes.md) · [Foundation](../archive/2026-10-08-rust-runtime-foundation-acceptance/proposal.md)
