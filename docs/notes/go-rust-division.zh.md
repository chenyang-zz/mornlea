---
doc_id: go-rust-ownership
doc_revision: 2026-12-26.1
language: zh-CN
counterpart: go-rust-division.md
---
# Go 与 Rust 的职责

[English](go-rust-division.md)

> **状态：** 历史 Go 工作区已退役。当前运行时与工具链归属统一位于 Rust（`packages/engine`）、Godot（`apps/mornlea-godot`）和 Python（`packages/agent`、`packages/audit`）。

- [当前架构](../architecture.zh.md)说明现行 Rust、Godot 与 Python 运行时。
- [目标架构](../architecture-target.zh.md)说明 Rust 核心与 Godot 呈现层边界。
- [运行时接口](../runtime-interface-architecture.zh.md)列出组件之间的契约。
- [架构规范](../../instructions/architecture.md)说明所有权和 ABI 边界。
