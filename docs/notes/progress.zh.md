---
doc_id: implementation-progress
doc_revision: 2026-12-26.2
language: zh-CN
counterpart: progress.md
---
# 开发进展

[English](progress.md)

## 当前可玩内容

- [生存玩法](gameplay.zh.md)包括采集、合成、建造、耕种、战斗和世界存档。Rust [服务端](lan-server.zh.md)以无图形模式运行在本机回环 TCP 上。
- 在[当前架构](../architecture.zh.md)中，历史 Go 工作区和过渡期 macOS 渲染器 `client_legacy` 均已退役。Rust 负责权威模拟、存储、协议、客户端核心、Godot 表现层扩展（`godot-rust`）以及数值引擎 `engine`。伙伴服务在独立的 Python 进程中运行。
- 现行契约版本见[兼容性矩阵](compatibility.zh.md)。

## 迁移进展

- [Rust 客户端核心](../../openspec/changes/rust-client-core/tasks.md)已完成清单中的实现任务。[Rust 服务端](../../openspec/changes/rust-authoritative-server/tasks.md)继续收尾主机时钟测试和主世界以外的伙伴生成等剩余项。
- 桌面呈现位于 Godot 项目（`apps/mornlea-godot/`），按[目标架构](../architecture-target.zh.md)采用纯 Rust（`godot-rust`）实现。[默认客户端切换](../../openspec/changes/godot-default-client-switch/proposal.md)跟踪发行打包与收尾条件。

各功能状态见[功能清单](../feature-backlog.md)，历史决策见[归档变更](../../openspec/changes/archive/)。
