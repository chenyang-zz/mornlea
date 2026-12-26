## Planning status and prerequisites

This revision changes planning artifacts only. Runtime behavior, version identities, current producers, tracked images, and default startup do not change. The current Go server and Go pilot client-core remain transition implementations; final ownership follows the [target architecture](../../../docs/architecture-target.md). The [archived pilot design](../archive/2026-09-20-pilot-godot-client-migration/design.md) is historical evidence, not authority for new runtime ownership.

Dependencies and runtime contracts are listed in the [migration map](../godot-default-client-switch/plans/00-cross-change-dispatch.md).

Interface baseline: the [target runtime interface map](../../../docs/runtime-interface-architecture.md) supplies the D0–T1 ownership and version register that the release manifest must enumerate. P14 consumes actual accepted implementation identities and real integration for every required family; its [v2 two-cycle evidence contract](plans/02-cycle-schema.md) binds each target, case and restore report to a clean build/run identity; the target catalog alone cannot satisfy either release cycle or rollback gate.

## Complete dependency gate

Consume the accepted F1/F2/F3 ledgers plus [terrain](../godot-production-terrain/tasks.md), [actors](../godot-complete-actors/tasks.md), [UI](../godot-ui-migration/tasks.md), [desktop devices](../godot-desktop-audio/tasks.md), [tooling](../godot-production-tooling/tasks.md), and [packaging](../godot-desktop-packaging/tasks.md). Record the concrete release feature/platform manifest; no required item can be hidden by removing it from a report. Two distinct release cycles must each bind source SHA, release/package identities, protocol/save versions, complete semantic/visual coverage, performance hard-error checks, local/remote behavior, and successful restore of the previous release. Re-running one build twice is not two cycles.

## Runtime and ABI retirement

Rust server owns the world; Rust client-core owns session/mirror/prediction; `packages/engine/crates/godot` owns the typed bridge, host orchestration, and pure Rust `godot-rust` `#[derive(GodotClass)]` presentation nodes. Inventory transitive dependencies and executable launch paths to prove the selected release has no Go real-time dependency and no embedded Python/Py4Godot runtime. Preserve Go only for identified offline tools and previous-release artifacts. The `client` renderer ABI v19 is not the pilot Go client-core header ABI; inventory both surfaces and consumers independently before removing either. Do not mass-delete Go directories while tools or a previous release still require them.

## Launcher and scoped contract transition

Implement native diagnostics before changing the main scene or removing Bootstrap (`app/bootstrap/{bootstrap,setup_required}.gd`). They must preserve unprepared source-project openability and identify missing/corrupt native GDExtension artifacts, target, and preparation action before activating feature nodes or starting a session. A native launcher is the final product path; GDScript never receives gameplay features.

The accompanying full `godot-client-pilot` delta scopes the pilot's current Go ownership and optional entry to pre-cutover operation and states the accepted product behavior. Update `packages/audit/godot_entrypoints_test.go`, project/bootstrap closure audits, Makefile entry points, and local validation requirements through red-first replacement tests. Optional-only guards remain active until their replacements are ready. Reject exemption flags or blanket test deletion: source/resource isolation, desktop scope, authority, pure-Rust GDExtension and GDScript isolation boundaries, and unrelated visual ownership must remain enforced.

## Release sequence and risks

First qualify the native launcher and all product closure tests while default startup stays unchanged. Then accumulate two release-cycle records. Only afterward apply the approved default switch. Finally remove unused pilot/old-runtime consumers one bounded node at a time with dependency and rollback evidence. Keep the old release artifact runnable throughout the cutover and retirement window.

A current save may be incompatible with the old release: rollback selects an explicitly compatibility-checked backup, never an implicit schema downgrade. A platform missing runtime or producer evidence blocks its required release acceptance. A failed new launch exits cleanly rather than mixing runtimes. Source deletion is postponed until the accepted retirement inventory proves no required consumer remains.

## Dependencies

[Dependencies](plans/03-parallel-readiness.md) · [Technical details](plans/04-refined-nodes.md) · [Foundation](../archive/2026-10-08-rust-runtime-foundation-acceptance/proposal.md)
