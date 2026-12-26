---
doc_id: implementation-progress
doc_revision: 2026-12-26.1
language: en
counterpart: progress.zh.md
---
# Development status

[简体中文](progress.zh.md)

## Playable today

- [Survival](gameplay.md) includes gathering, crafting, building, farming, combat and persistent worlds. Single-player runs an in-process server. The [LAN server](lan-server.md) supports up to eight players on a trusted network.
- In the [default runtime](../architecture.md), Go owns authoritative simulation, storage and the client session. Rust supplies the numerical engine `engine`; the transitional macOS renderer `client_legacy` has been retired. The companion service runs in a separate Python process.
- The [compatibility matrix](compatibility.md) lists current protocol, save and ABI versions.

## Migration

- The [Rust client core](../../openspec/changes/rust-client-core/tasks.md) has completed its tracked implementation tasks. The [Rust server](../../openspec/changes/rust-authoritative-server/tasks.md) remains opt-in. Open items include parity evidence, host clock tests and companion spawning outside the Overworld.
- The Godot desktop pilot is optional. The [target architecture](../architecture-target.md) describes Rust authority and Godot presentation implemented in pure Rust (`godot-rust`). The [default-client switch](../../openspec/changes/godot-default-client-switch/proposal.md) is planned.

See the [feature list](../feature-backlog.md) for individual items and [archived changes](../../openspec/changes/archive/) for historical decisions.
