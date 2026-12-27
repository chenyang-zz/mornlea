---
doc_id: architecture
doc_revision: 2026-12-26.2
language: zh-CN
counterpart: architecture.md
---
# Mornlea 当前架构

[目标架构](architecture-target.zh.md)定义了服务端、客户端和呈现层的长期运行时职责边界。

## Godot 桌面客户端

桌面客户端项目根目录为 `apps/mornlea-godot/`，按粗粒度 feature 组织，并使用仅支持 macOS、Windows、Linux 的 `platform/desktop` 目标。Godot 客户端由纯 Rust `godot-rust`（`packages/engine/crates/godot`）同时负责 `client` 会话适配与 Godot 宿主及功能呈现节点，纯 GDScript 仅限于 `app/bootstrap/{bootstrap,setup_required}.gd` 的缺失原生库诊断。Android、iOS、Web 和主机平台不在范围内。

## 1. 系统总览

Mornlea 由 Rust 工作区（`packages/engine`）、Godot 桌面项目（`apps/mornlea-godot`）与独立 Python 伙伴 Agent 服务（`packages/agent`）组成。历史 Go 工作区以及过渡期 Darwin 窗口与 GPU crate `client_legacy` 均已退役。Rust 负责权威模拟、协议与传输、存储、客户端镜像与预测、无窗口数值内核（`engine`）以及 Godot 呈现编排（`godot`）；Python 只运行 Planner、Dialogue 与 compact memory。Rust 与 Python 只经 loopback HTTP/MCP 合同（`packages/contracts/companion-agent`）协作，不存在可切换的第二套权威实现。

## 2. 服务端权威与客户端镜像

服务端是世界、玩家、伙伴、库存和玩法状态的唯一权威。客户端提交输入意图，保存经过验证的权威镜像，并可为本地响应进行可纠正的预测；预测结果不能反向确认服务端结算。

权威状态变更在服务端 tick 内按固定阶段串行结算，再通过协议发布。客户端渲染和 UI 只消费镜像与本地呈现状态，不直接读取或修改权威模拟。

## 3. Memory/TCP 共用路径

本地进程内运行使用 Memory transport，远程或回环运行使用 TCP transport；两者复用同一 packet/codec 契约（`packages/engine/crates/protocol`）、登录准入状态机、会话装配和权威模拟（`packages/engine/crates/server`）。Memory 只改变传送介质，不提供绕过登录、输入校验或服务端裁决的同进程特权路径。

服务端与模拟层在两种传输下消费相同的已验证命令，因此本地和远程模式共享行为语义。

## 4. 独立伙伴 Agent 服务

伙伴链路的依赖和写权限固定如下：

```text
Rust Server / Agent HTTP client ──loopback HTTP v1──> Python FastAPI / LangGraph
Python MCP SDK                  ──loopback MCP v1───> Rust frozen SnapshotRegistry
Rust tick ──strict decode + current-world revalidation──> Task Runner ──> world writes
Python SQLite <──compact MemoryState CAS──> Rust companions.ai recovery mirror
```

Rust 服务端唯一拥有伙伴身体、背包、任务/FIFO、generation、snapshot、最终计划校验与全部世界写入。Python 返回候选 Plan、Dialogue proposal 和 memory 结果；MCP 六工具只读 33×17×33 frozen terrain projection 或做纯候选校验，不能提交 `CompanionAction`。服务端不 shell-out、FFI 或嵌入 Python，也不负责启动/监护 Agent 进程。

Agent、MCP 或 provider 不可用时，权威世界、已有 Running 任务与 FIFO 继续推进；新规划以稳定 `PlannerUnavailable` 失败，Dialogue 跳过。任何失败都不引入 direct-model fallback，也不能把恢复镜像当成正常 Dialogue 提示来源。

Python 服务使用 Python 3.12、FastAPI、LangChain/LangGraph、单 Uvicorn worker 和单 SQLite writer。Planner 与 Dialogue 每次创建 transient graph，不保存 checkpoint。SQLite 只保存 namespace lease/fencing、每伙伴 epoch、summary/revision/operation 与 tombstone/CAS 元数据；不保存 plan、task、FIFO、snapshot、prompt、messages、persona、line 或 proposal。Python 是运行期摘要权威，服务端 `companions.ai` 镜像只用于数据库丢失或进程重启后的 reconcile。

服务端与 Python 各自限制全局 4 个 Planner/Dialogue run、同一伙伴 1 个在途且无等待队列；模型调用默认/硬上限 3/5，自主工具 4/8，总时限 30/60 秒。snapshot registry 以 caller deadline 加 5 秒 TTL 持有最多四份 immutable snapshot；取消后立即拒绝新 lookup，已取得 view 的 handler 在有界 loop、编码和 response commit checkpoint 观察取消后丢弃完整结果。权威 tick 只发布/接收有界不可变值，不执行 Agent HTTP、MCP、模型、SQLite 或 JSON 编码 I/O。

终态 Dialogue 先返回未提交 proposal。服务端在 tick 边界重验后建立 accepted reservation，之后 generation 变化不撤销该 reservation；只有 operation/epoch 对应的 CAS commit 确认成功，服务端才更新镜像并广播一次台词。active↔inactive 每次推进 memory epoch；active canonical-zero、active nonzero mirror 与 inactive tombstone 各有严格 replay identity，higher epoch 会 fence 全部旧结果。安全关服依次停止新聊天、取消并等待 worker、冻结队列/actor、保存最终状态、flush 世界、release namespace，再关闭 MCP 与世界存储；保存或 flush 失败时保持组件可重试。

## 5. 工作区与依赖

[Rust 工作区](../packages/engine/AGENTS.md)统一管理核心 crate（`domain`、`engine`、`world`、`protocol`、`storage`、[服务端](../packages/engine/crates/server/AGENTS.md)、[客户端](../packages/engine/crates/client/AGENTS.md) 与 `godot`）。共享伙伴契约位于 `packages/contracts/companion-agent`，可选伙伴服务位于 `packages/agent`。服务端生产代码不依赖客户端。

[Python 审计包](../packages/audit/AGENTS.md)独立检查模块边界、运行时隔离与文档契约。[版本矩阵](notes/compatibility.zh.md)列出当前契约版本。

## 6. `engine`

`engine` 是 mesh/light、collision、raycast、physics tick 积分、worldgen、LOD shell、流体规则求值/重扫扫描与寻路的唯一生产实现。该 crate 保持无窗口，不拥有权威世界状态，不执行文件或网络 I/O，也不承载伤害、库存、权限或 tick 编排等业务规则。

安全 Rust 调用方（`packages/engine/crates/world`、`packages/engine/crates/server` 与 `packages/engine/crates/client`）通过[原生契约](../packages/engine/crates/engine/src/native/AGENTS.md)调用。外部 C ABI 绑定（`packages/engine/include/mornlea_engine.h`、`packages/engine/crates/engine/src/ffi.rs`）与边界测试同步演进，调用结束后任一侧都不得保留对方指针。

## 7. 已退役的历史组件

历史 Go 工作区和过渡期 `client_legacy` crate（Darwin 窗口、进程内 WKWebView 前端、wgpu 渲染器与 `mornlea_client.h` C ABI）均已退役。桌面呈现统一面向 `apps/mornlea-godot/` 下的 Godot 宿主。

## 8. 发布单元

无图形 Rust 服务端 `mornlea-server`（`packages/engine/crates/server`）不依赖窗口或 GPU 栈。

Godot 桌面发行单元由 Godot 可执行文件、项目 `.pck` 与 Rust GDExtension（`libmornlea_godot`）共同组成，必须同次构建成套分发、不可跨版本混装。

## 9. 并发与数据边界

[架构规范](../instructions/architecture.md)规定消息所有权与实时路径的工作上限。[持久化模块](../packages/engine/crates/server/src/store/AGENTS.md)通过有界队列隔离磁盘读写。协议、存档和 FFI 入口在分配、遍历或写入前校验类型、长度、数量、容量和版本。

## 10. 行为规格、实现进度和历史设计入口

当前可观察行为以代码、测试和 [`openspec/specs/`](../openspec/specs/) 为准。进行中的变更记录在 [`openspec/changes/`](../openspec/changes/)。

[开发进展](notes/progress.zh.md)概括当前状态。[归档变更](../openspec/changes/archive/)保留历史决策。另见[文档索引](README.zh.md)。
