---
doc_id: implementation-progress
doc_revision: 2026-12-26.2
language: en
counterpart: progress.zh.md
---
# Development status

[简体中文](progress.zh.md)

## Playable today

- [Survival](gameplay.md) includes gathering, crafting, building, farming, combat and persistent worlds. The Rust [server](lan-server.md) runs headless over loopback TCP.
- In the [current architecture](../architecture.md), the legacy Go workspace and transitional macOS renderer `client_legacy` have been retired. Rust owns authoritative simulation, storage, protocol, the client core, the Godot presentation extension (`godot-rust`), and the numerical engine `engine`. The companion service runs in a separate Python process.
- The [compatibility matrix](compatibility.md) lists current contract versions.

## Migration

- The [Rust client core](../../openspec/changes/rust-client-core/tasks.md) has completed its tracked implementation tasks. The [Rust server](../../openspec/changes/rust-authoritative-server/tasks.md) continues closing remaining items such as host clock tests and companion spawning outside the Overworld.
- Desktop presentation lives in the Godot project (`apps/mornlea-godot/`), aligned with the [target architecture](../architecture-target.md) in pure Rust (`godot-rust`). The [default-client switch](../../openspec/changes/godot-default-client-switch/proposal.md) tracks release packaging and completion criteria.

See the [feature list](../feature-backlog.md) for individual items and [archived changes](../../openspec/changes/archive/) for historical decisions.
