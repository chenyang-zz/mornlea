# Runtime migration map

[Target runtime interfaces](../../../../docs/runtime-interface-architecture.md) define boundary ownership. Each linked task list records current progress.

| Stage and status | Technical details |
| --- | --- |
| [F1 numerical closure](../../archive/2026-09-27-rust-native-numerical-closure/tasks.md) | [Foundation packets](../../archive/2026-09-27-rust-native-numerical-closure/plans/00-foundation.md) and its linked provider/adapter/closure packets |
| [F1 final foundation acceptance](../../archive/2026-10-08-rust-runtime-foundation-acceptance/tasks.md) | [Observed rejection and mandatory acceptance](../../archive/2026-10-08-rust-runtime-foundation-acceptance/plans/00-acceptance.md) |
| [F2 authoritative server](../../rust-authoritative-server/tasks.md) | [S1 contract](../../rust-authoritative-server/plans/00-execution.md), [core seams](../../rust-authoritative-server/plans/02-core-seams.md), [server slices](../../rust-authoritative-server/plans/01-server-slices.md) |
| [F3 client core and bridge](../../rust-client-core/tasks.md) | [C1/C2/G1 contract](../../rust-client-core/plans/00-client-contract.md), [family schema](../../rust-client-core/plans/02-family-schemas.md), [client slices](../../rust-client-core/plans/01-client-slices.md) |
| [P8 terrain](../../godot-production-terrain/tasks.md) | [Terrain packets](../../godot-production-terrain/plans/worker-packets.md) |
| [P9 actors](../../godot-complete-actors/tasks.md) | [Actor packets](../../godot-complete-actors/plans/worker-packets.md) |
| [P10 UI](../../godot-ui-migration/tasks.md) | [UI packets](../../godot-ui-migration/plans/worker-packets.md) |
| [P11 desktop audio/input](../../godot-desktop-audio/tasks.md) | [Desktop packets](../../godot-desktop-audio/plans/worker-packets.md) |
| [P12 tooling/evidence](../../godot-production-tooling/tasks.md) | [Tooling packets](../../godot-production-tooling/plans/worker-packets.md), [evidence schema](../../godot-production-tooling/plans/02-evidence-schema.md) |
| [P13 packaging](../../godot-desktop-packaging/tasks.md) | [Release packets](../../godot-desktop-packaging/plans/worker-packets.md), [local supervision](../../godot-desktop-packaging/plans/02-local-supervision.md), [platform preparation](../../godot-desktop-packaging/plans/03-platform-preparation.md) |
| [P14 cutover](../tasks.md) | [Cutover packets](worker-packets.md), [cycle schema](02-cycle-schema.md) |

F2 S2 includes the common transport contract and both Memory and TCP adapters. F3 consumes those contracts. The Godot features consume F3 presentation data. Tooling records capture identity before producer handoff. Desktop release and rollback evidence precede a default switch.

F3 contract1.2 includes checked supporting values, InputAction/ContainerToken admission, MiningState projection and Section/LodTile terrain keys. [Supporting values](../../rust-client-core/plans/05-supporting-values.md) and [exact G1 facade](../../rust-client-core/plans/06-godot-facade.md) complete those future declarations. P10's local PresentationControls contract separates settings/menu/focus from world intent. These packets contain planned decisions, not already callable APIs; the owner must land compiling code/examples and record the accepted SHA before disjoint consumers start. Rollback of a shared contract includes every consumer of that version; ordinary provider rollback stays within its exact files.
