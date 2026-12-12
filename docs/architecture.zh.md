---
doc_id: architecture
doc_revision: 2026-12-12.2
language: zh-CN
counterpart: architecture.md
---
# Mornlea 当前架构

默认运行时与[目标架构](architecture-target.zh.md)的区别在于服务端、客户端核心和呈现层的职责分配。

## 迁移期 Godot pilot（不是终局架构）

迁移项目根目录为 `apps/mornlea-godot/`，按粗粒度 feature 组织，并使用仅支持 macOS、Windows、Linux 的 `platform/desktop` 目标。当前 pilot 使用内嵌 Python host、Go client-core 和 Rust Godot adapter。这些是迁移 seam：Python 保持为终局 Godot feature 语言，而 Go client-core 及其 c-shared 边界将由 Rust client-core 替代。Android、iOS、Web 和主机平台不在范围内。

## 1. 系统总览

Mornlea 由 Go 应用、独立 Python 伙伴 Agent 服务与两个 Rust `cdylib` 组成。Go 持有应用装配、世界与权威模拟、协议与传输、存储、客户端镜像，以及渲染的 CPU 布局和上传编排；Python 只运行 Planner、Dialogue 与 compact memory；Rust `mornlea_engine` 提供无窗口数值内核，Rust `mornlea_client` 提供 Darwin 窗口、事件和 GPU 后端。Go 与 Rust 只经既定 C ABI bridge 协作；Go 与 Python 只经 loopback HTTP/MCP 合同协作，不存在可切换的第二套权威实现。

## 2. 服务端权威与客户端镜像

服务端是世界、玩家、伙伴、库存和玩法状态的唯一权威。客户端提交输入意图，保存经过验证的权威镜像，并可为本地响应进行可纠正的预测；预测结果不能反向确认服务端结算。

权威状态变更在服务端 tick 内按固定阶段串行结算，再通过协议发布。客户端渲染和 UI 只消费镜像与本地呈现状态，不直接读取或修改权威模拟。

## 3. Memory/TCP 共用路径

普通本地游戏使用 Memory transport，远程游戏使用 TCP transport；两者复用同一 packet/codec 契约、登录状态机、会话装配和权威模拟。Memory 只改变传送介质，不提供绕过登录、输入校验或服务端裁决的同进程特权路径。

`packages/shared/network` 负责会话与传输编排：共享 stream 接口、Play endpoint 门面、登录状态机和 Memory transport，并以别名再导出对协议消息子包 `packages/shared/network/protocol`（packet/message/registry/snapshot 协议层）与编解码子包 `packages/shared/network/codec`（packet↔wire 编解码与帧封装）保持既有 `network.X` 消费面；`packages/shared/network/tcp` 负责 TCP listener、dial、stream 实现，且只承担 transport 职责。Host 与模拟层消费相同的已验证命令，因此本地和远程模式共享行为语义。

## 4. 独立伙伴 Agent 服务

伙伴链路的依赖和写权限固定如下：

```text
Go Host / Agent HTTP client ──loopback HTTP v1──> Python FastAPI / LangGraph
Python MCP SDK             ──loopback MCP v1───> Go frozen SnapshotRegistry
Go tick ──strict decode + current-world revalidation──> Task Runner ──> world writes
Python SQLite <──compact MemoryState CAS──> Go companions.ai v5 recovery mirror
```

Go 服务端仍唯一拥有伙伴身体、背包、任务/FIFO、generation、snapshot、最终计划校验与全部世界写入。Python 返回候选 Plan、Dialogue proposal 和 memory 结果；MCP 六工具只读 33×17×33 frozen terrain projection 或做纯候选校验，不能提交 `CompanionAction`。Go 不 shell-out、FFI 或嵌入 Python，也不负责启动/监护 Agent 进程。

Agent、MCP 或 provider 不可用时，权威世界、已有 Running 任务与 FIFO 继续推进；新规划以稳定 `PlannerUnavailable` 失败，Dialogue 跳过。任何失败都不引入 direct-model fallback，也不能把恢复镜像当成正常 Dialogue 提示来源。

Python 服务使用 Python 3.12、FastAPI、LangChain/LangGraph、单 Uvicorn worker 和单 SQLite writer。Planner 与 Dialogue 每次创建 transient graph，不保存 checkpoint。SQLite 只保存 namespace lease/fencing、每伙伴 epoch、summary/revision/operation 与 tombstone/CAS 元数据；不保存 plan、task、FIFO、snapshot、prompt、messages、persona、line 或 proposal。Python 是运行期摘要权威，Go `companions.ai` v5 镜像只用于数据库丢失或进程重启后的 reconcile。

Go 与 Python 各自限制全局 4 个 Planner/Dialogue run、同一伙伴 1 个在途且无等待队列；模型调用默认/硬上限 3/5，自主工具 4/8，总时限 30/60 秒。snapshot registry 以 caller deadline 加 5 秒 TTL 持有最多四份 immutable snapshot；取消后立即拒绝新 lookup，已取得 view 的 handler 在有界 loop、编码和 response commit checkpoint 观察取消后丢弃完整结果。权威 tick 只发布/接收有界不可变值，不执行 Agent HTTP、MCP、模型、SQLite 或 JSON 编码 I/O。

终态 Dialogue 先返回未提交 proposal。Go 在 tick 边界重验后建立 accepted reservation，之后 generation 变化不撤销该 reservation；只有 operation/epoch 对应的 CAS commit 确认成功，Go 才更新 v5 镜像并广播一次台词。active↔inactive 每次推进 memory epoch；active canonical-zero、active nonzero mirror 与 inactive tombstone 各有严格 replay identity，higher epoch 会 fence 全部旧结果。安全关服依次停止新聊天、取消并等待 worker、冻结队列/actor、保存最终 v5、flush 世界、release namespace，再关闭 MCP 与世界存储；保存或 flush 失败时保持组件可重试。

## 5. 工作区与依赖

[Go 工作区](../go.work)包含五个模块。共享契约和领域类型在 `packages/contracts`、`packages/shared`。独立的[服务端](../packages/server/AGENTS.md)与[客户端](../packages/client/AGENTS.md)使用这些类型，开发工具在 `packages/tools`。服务端生产代码不依赖客户端。

[Python 审计包](../packages/audit/AGENTS.md)独立检查模块依赖、运行时隔离与兼容性。[版本矩阵](notes/compatibility.zh.md)列出当前协议、存档和 ABI 版本。

## 6. `mornlea_engine`

`mornlea_engine` 是 mesh/light、collision、raycast、physics tick 积分、worldgen、LOD shell 与流体规则求值/重扫扫描的唯一生产实现；流体的队列、预算、游标与冲毁结算编排仍在 Go（`packages/server/fluid` 与 `packages/server/sim/realm` 经 `packages/shared/nativeabi` 调用流体 kernel）。该 crate 保持无窗口，不拥有权威世界状态，不执行文件或网络 I/O，也不承载伤害、库存、权限或 tick 编排等业务规则。

Go 侧只有 `packages/shared/nativeabi` 可以接触该 ABI；领域包构造语义输入并解码结果。header、Rust FFI、Go bridge、ABI 版本和跨语言一致性检查必须成套演进，调用结束后任一侧都不得保留对方指针。

## 7. `mornlea_client`

`mornlea_client` 持有 Darwin 窗口与事件采集、进程内 WKWebView 菜单层、GPU 资源、shader、render pass、窗口 surface 和离屏渲染。窗口型 UI（主菜单/设置/暂停/F3）由内嵌的 Vite + TypeScript + React 前端经 WKWebView 呈现，资产经 `mornlea://` scheme handler 从 Rust 内嵌字节供给；常显 HUD、背包/合成、人物页、工作台、箱子、熔炉及 tooltip 同样由前端呈现，生产帧不再准备或提交面板 GPU 实例。`-connect` 是交互联机入口，首次下行即挂载同一前端；只有 capture/benchmark 保持无窗口、无 WebView。Go 不导入 WebGPU 绑定，只通过 `packages/client/client` 提供的 client ABI bridge 使用窗口和 renderer 领域接口。

客户端 ABI 与引擎 ABI 独立演进。header、Rust FFI、`packages/client/client` bridge、版本和跨语言检查必须同步更新；失败或容量不足不能发布部分输出。

renderer 已拥有由 MRW1 原子更新的紧凑 `RenderWorld` 派生缓存，Go Mirror 仍是客户端逻辑状态的真相来源。该缓存入口目前只由 Rust/Go 测试驱动，尚未接入 `packages/client/cmd/mornlea/app`；Go 仍持有生产 mesh 调度、connectivity/visibility、逐 section upload 与 draw 输入，迁移这些职责属于后续 change。

## 8. 图形客户端与无图形专服 release unit

Darwin 图形客户端 `mornlea` 同时依赖同一次构建的 `mornlea_engine` 与 `mornlea_client`，不能跨构建混装 ABI 组件。无图形专服 `mornlea-server` 不依赖 `mornlea_client`、窗口或 GPU 栈，但权威物理和空间查询仍依赖同次构建的 `mornlea_engine`。

Linux 专服发布单元由 `mornlea-server` 与相邻的 `libmornlea_engine.so` 组成，并通过 `$ORIGIN` 加载。二者必须作为一个不可跨版本混装的 release unit 分发。

## 9. 并发与数据边界

[架构规范](../instructions/architecture.md)规定消息所有权与实时路径的工作上限。[持久化模块](../packages/server/server/persistence/AGENTS.md)通过有界队列隔离磁盘读写。协议、存档和 FFI 入口在分配、遍历或写入前校验类型、长度、数量、容量和版本。

## 10. 行为规格、实现进度和历史设计入口

当前可观察行为以代码、测试和 [`openspec/specs/`](../openspec/specs/) 为准。进行中的变更记录在 [`openspec/changes/`](../openspec/changes/)。

[开发进展](notes/progress.zh.md)概括当前状态。[归档变更](../openspec/changes/archive/)保留历史决策。另见[文档索引](README.zh.md)。
