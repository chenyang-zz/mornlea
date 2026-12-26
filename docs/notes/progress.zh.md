---
doc_id: implementation-progress
doc_revision: 2026-12-26.1
language: zh-CN
counterpart: progress.md
---
# 开发进展

[English](progress.md)

## 当前可玩内容

- [生存玩法](gameplay.zh.md)包括采集、合成、建造、耕种、战斗和世界存档。单人模式在进程内运行服务端。[局域网服务端](lan-server.zh.md)支持可信网络内最多八人联机。
- [默认运行时](../architecture.zh.md)由 Go 负责权威模拟、存储和客户端会话。Rust 提供数值引擎 `engine`，过渡期 macOS 渲染器 `client_legacy` 已退役。伙伴服务在独立的 Python 进程中运行。
- 现行协议、存档和 ABI 版本见[兼容性矩阵](compatibility.zh.md)。

## 迁移进展

- [Rust 客户端核心](../../openspec/changes/rust-client-core/tasks.md)已完成清单中的实现任务。[Rust 服务端](../../openspec/changes/rust-authoritative-server/tasks.md)仍需显式启用，待完成项包括行为一致性验证、主机时钟测试和主世界以外的伙伴生成。
- Godot 桌面端仍为可选试验版本。[目标架构](../architecture-target.zh.md)由 Rust 负责权威逻辑，并由 Godot 搭配纯 Rust（`godot-rust`）负责呈现。[默认客户端切换](../../openspec/changes/godot-default-client-switch/proposal.md)尚在计划中。

各功能状态见[功能清单](../feature-backlog.md)，历史决策见[归档变更](../../openspec/changes/archive/)。
