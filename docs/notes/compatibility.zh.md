---
doc_id: compatibility-guide
doc_revision: 2026-12-13.1
language: zh-CN
counterpart: compatibility.md
---
# 兼容性与升级

[English](compatibility.md) · [局域网服务端](lan-server.zh.md) · [玩法](gameplay.zh.md)

两种语言的版本表均由 `packages/audit` 对照源码常量核验。

## 当前版本矩阵

| 契约 | 当前版本 | 权威源码常量 |
|---|---|---|
| protocol | v45 | `packages/shared/network/protocol/packet.go` `ProtocolVersion` |
| engine ABI | v11 | `packages/engine/include/mornlea_engine.h` `MORNLEA_ENGINE_ABI_VERSION`；Rust `engine/src/ffi.rs` `ABI_VERSION` |
| client ABI | v19 | `packages/engine/include/mornlea_client.h` `MORNLEA_CLIENT_ABI_VERSION`；Rust `client_legacy/src/ffi.rs` `CLIENT_ABI_VERSION` |
| benchmark scenario | v23 | `packages/client/cmd/mornlea/benchmark/benchmark.go` `scenarioVersion` |

## 线上协议

- 当前协议版本见上方矩阵（定义在 `packages/shared/network/protocol` 的 `ProtocolVersion`，根包 `packages/shared/network` 别名再导出）；所有不匹配版本都会在握手阶段、进入 Play 前被稳定拒绝，不提供版本协商或降级解码；
- 逐版语义以 `packages/shared/network/protocol/packet.go` 顶部注释为准，本文不再逐版重写；
- 客户端只声明按键意图，权威结算全在服务端；`SaturationZero` 是瞬态提示位、不入任何存档，饱和度与疲劳数值是纯服务端量、不占 wire 字段；`DayPhaseOffset` 只经世界 metadata 持久化，不进玩家存档。

### 历史：协议 v26–v34 逐版说明（截至协议 v34 的原文）

- 线上协议为 v34（定义在 `packages/shared/network/protocol` 的 `ProtocolVersion`，根包 `packages/shared/network` 别名再导出）；所有不匹配版本都会在握手阶段、进入 Play 前被稳定拒绝，不提供版本协商或降级解码；更早版本的逐版语义见 `packages/shared/network/protocol/packet.go` 顶部注释；
- 近几版协议全部是既有 packet 尾部追加或新增消息，v34 起 `PassiveState` record 步长例外由 37 变为 38，其余既有长度上限不变，也不新增 `RejectReason`：
  - v26 新增 Play S→C ID 20 `PlaceBlockSucceeded(sequence)`，只回发给放置发起会话作为成功放置确认；
  - v27 新增 Play C→S ID 14 `BoneMeal`，与 `TillSoil` 同形（序号 + 朝向），目标格由权威射线决定；
  - v28 在 `PlayerInput` 尾部 `Eating` 之后追加 1 字节 `Sprinting` 疾跑意图位；
  - v29 在 `PlayerState` 尾部 `Hunger` 之后、`WorldTimeTicks` 之前追加 1 字节 `SaturationZero` 饱和度归零提示位；
  - v30 新增 Play S→C ID 22/23/24 三类夜行者消息 `HostileSpawn`/`HostileState`/`HostileDespawn`：每类为 `ServerTick` u64 加 count u8 加至多 64 条按 ID 严格升序的记录（spawn 携带 ID/维度/位置/朝向/生命，state 携带 ID/位置/速度/朝向/生命，despawn 只携带 ID），按会话视野订阅发布；
  - v31 在 `PlayerState` 尾部 `SaturationZero` 之后、`WorldTimeTicks` 之前追加 2 字节 `DayPhaseOffset` 显示相位偏移（u16，值域 `0..23999`，越界在校验与编解码处稳定拒绝）；显示相位按 `(WorldTimeTicks + DayPhaseOffset) % 24000` 计算，偏移只平移呈现相位、不回写绝对时间；
- v32 在 Play S→C registry 尾部追加 ID 25 `CombatHit(ServerTick, Damage, TargetKind)`；固定 10-byte 载荷只私发给成功攻击的玩家会话，受击者、旁观者、trusted observer 与 hostile 攻击目标均不接收；
- v33 在 Play S→C registry 尾部追加 ID 26/27/28 三类被动牛消息 `PassiveSpawn`/`PassiveState`/`PassiveDespawn`：每类为 `ServerTick` u64 加 count u8 加至多 64 条按 ID 严格升序的记录（spawn 携带 ID/维度/位置/朝向/生命，state 携带 ID/位置/速度/朝向/生命，despawn 只携带 ID），按会话视野订阅发布；
- v34 在 `PassiveState` record 尾部 `Health` 之后追加 1 字节放牧标志 `Grazing`（u8，仅 0/1 合法，越界在校验与编解码处稳定拒绝；record 步长由 37 变为 38）；放牧态是瞬态呈现位、不入任何存档；
- 客户端只声明按键意图，权威结算全在服务端；`SaturationZero` 是瞬态提示位、不入任何存档，饱和度与疲劳数值是纯服务端量、不占 wire 字段；`DayPhaseOffset` 只经世界 metadata v3 持久化，不进玩家存档。

## engine 与 client ABI

- 数值引擎的 engine ABI 版本见上方矩阵：同一次构建的 Go binary 与 `libmornlea_engine` 是不可跨版本混装的 release unit；`packages/shared/nativeabi`、C header 和 Rust 动态库必须同步替换，不提供旧版 fallback；逐版变化见 `packages/engine/crates/engine/src/ffi.rs` 中 `ABI_VERSION` 处的注释；
- 图形客户端的 client ABI 版本见上方矩阵：同一次构建的 `mornlea` 与 `libmornlea_client_legacy.dylib` 是不可跨版本混装的 release unit；无图形专服不链接 client 库，不受 client ABI 演进影响；无参数 identity export `mornlea_client_abi_version()` 只报告实际动态库身份，不接收期望版本，也不执行协商或返回 client status；逐版变化见 `packages/engine/crates/client_legacy/src/ffi.rs` 中 `CLIENT_ABI_VERSION` 处的注释；
- 协议、服务端存档格式和 benchmark scenario 分别独立于两条 ABI。

### 历史：engine ABI v10 与 client ABI v12–v14 说明（原文）

- 数值引擎的 engine ABI 为 v10：同一次构建的 Go binary 与 `libmornlea_engine` 是不可跨版本混装的 release unit；v10 相对 v9 的变化是把 worldgen 请求固化为 `MGW1` layout 3 的 15 材质契约（v9 曾在 v8 mesh registry surface 上增加流体批量求值与重扫入口），`packages/shared/nativeabi`、C header 和 Rust 动态库必须同步替换，不提供旧版 fallback；
- 图形客户端的 client ABI 为 v14：同一次构建的 `mornlea` 与 `libmornlea_client.dylib` 是不可跨版本混装的 release unit；无图形专服不链接 client 库，不受 client ABI 演进影响；
- 无参数 identity export `mornlea_client_abi_version()` 只报告实际动态库身份 14，不接收期望版本，也不执行协商或返回 client status；
- selected-main v13 的 28 个 versioned exports 与当前 v14 的 29 个 versioned exports 在版本不匹配时都返回 `ABI_VERSION`，并在读取语义输入或改变 window、renderer、capture、UI/cache 状态前拒绝调用；
- v14-only 的 `mornlea_client_render_apply_world_updates` 在 selected-main v13 动态库中不存在；要求该 MRW1 symbol 的 v14 bridge 与 v13 动态库组合时必须在 link、load 或 bind 阶段硬失败，不进入 FFI body、不返回 client status，也不使用兼容入口或 fallback；
- v13 引入 window composite capture：保留两段式容量查询、紧凑 top-down BGRA8 输出与 Go `Window.Capture` bridge；v14 原样保留该 surface 及菜单/游戏帧循环中 poll 后、render 前的 single-outstanding capture pump；
- v12 引入进程内 WKWebView 菜单桥：`render_upload_ui_font` 出口与帧 TLV tag 9 UI 段（layout v1–v4 编解码）退役（下发即 `INVALID_ARGUMENT`），新增 `ui_push_state` JSON 状态下行出口，`render_drain_ui_events` 签名不变、字节格式改为版本化 JSON 事件信封（空队列 0 字节）；这些 surface 在 v13 与 v14 中继续保留；

## Rust 存档

Rust 服务端独占写入权。世界元数据、玩家、伙伴、敌对生物、被动生物、区块和 Region 索引都只保留一种当前格式，不记录格式版本号。开发期间布局可能改变。请重新生成旧开发存档和备份，服务端不提供迁移。

读取时校验记录标识、长度、CRC-32C 和各字段的取值。写入修订号用于排序和重试。Region 从两份索引中选择代次最高的有效提交。当前区块损坏时，服务端可从仍然有效的备用记录恢复，并用更高的修订号重写。异常退出后，各文件可以分别恢复，多个文件之间没有统一的事务。

## 备份与还原

请在正常关服并完成写盘后复制整个世界目录，或让持有世界锁的服务端创建具名备份。`.mornlea-world-backup.json` 记录源目录和世界种子。

在临时运行目录下为世界副本和备份分别指定独立目录。用 `scripts/rust-server-opt-in.sh activate --world <world> --backup <backup> --run-dir <run> --rust-bin <binary>` 创建或校验备份并启动服务端。加上 `--dry-run` 可预检。执行 `scripts/rust-server-opt-in.sh restore --manifest <run>/activation-manifest.json` 时，工具先核对备份身份和内容摘要，再停止写入、原子交换目录并保留被替换的世界。还原完成后服务端保持停止。中断后用同一份清单重试。

## 内嵌默认材质包

- 内嵌默认包为 Pastelcraft 子集（MIT，作者 XradicalD，版本 `Pastelcraft 1.21.11 [R21]`；
  来源、改名映射与逐文件哈希见 `packages/client/assets/packs/pastelcraft/` 的
  `ATTRIBUTION.md`/`PROVENANCE.json`），替代此前的 Pixel Perfection 子集
  （CC BY-SA 4.0）；牛肉图标仍沿用 OpenGameArt `16x16 Food`（CC0），牛皮与牛头
  仍是程序化像素；
- 槽位名（`textures/<name>.png`）、`pack.json` 契约（`format=1`）、16×16/≤64KiB
  全包拒绝语义与缺槽位程序化回退均不变，用户目录 override 按同名槽位继续生效；
- `openspec/specs` 无需为本次换肤变更：`texture-pack-loading` 的行为契约未动，
  变化的只是默认包内的像素内容（随所属 change 的 delta spec 生效与归档时同步）。

## benchmark 报告兼容

- benchmark producer 的当前 scenario 版本见上方矩阵，固定输入仍是七名远端玩家、零伙伴、不注入聊天，被测世界不注水且不含农业方块；scenario 版本变化记录的是被测进程本身的改变（HUD 固定上传布局与保留面最坏组合、每帧实例前缀字节数、HUD 图集列数、稳定方块与 mesh registry、worldgen ABI、权威 tick 工作量等），性能数值只在同 scenario 版本内可比；逐版理由见 `packages/client/cmd/mornlea/benchmark/benchmark.go` 中 `scenarioVersion` 处的注释与 [性能基线](perf-baseline.md)；
- 旧 scenario 版本的报告仍可读取并做同版本比较；跨 scenario 比较只接受 `packages/tools/perfcheck/compare.go` 允许的唯一显式迁移，当前是 `--allow-scenario-upgrade 22:23`，更早的迁移授权已退役，只作归档证据；
- 跨 transport 比较要求两侧 scenario 版本与 `git_commit` 都一致，否则拒绝；
- 性能数值只记录，不改变退出状态；报告结构、来源身份、真实 overflow、数据丢失和 I/O 错误仍然硬失败。

### 历史：scenario v22 时期说明（原文）

- benchmark producer 为 scenario v22，固定输入仍是七名远端玩家、零伙伴、不注入聊天，被测世界不注水且不含农业方块（v22 起固定世界在合格草地上方确定性新增自然短草）；scenario 版本变化记录的是被测进程本身的改变（HUD 固定上传布局与保留面最坏组合、每帧实例前缀字节数、HUD 图集列数、稳定方块与 mesh registry、worldgen ABI、权威 tick 工作量等），性能数值只在同 scenario 版本内可比；
- 旧 scenario 版本的报告仍可读取并做同版本比较；跨 scenario 比较只接受显式 `--allow-scenario-upgrade 21:22`，这是当前唯一显式迁移授权（历史的 `20:21` 随 producer 升到 scenario v22 退役，只作归档证据，不再是当前可授权迁移）；
