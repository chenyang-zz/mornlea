# Mornlea

<p align="center">
  <img src="https://img.shields.io/badge/Rust-1.97.1-f74c00" alt="Rust 1.97.1">
  <img src="https://img.shields.io/badge/Godot-4.7.2-478cbf" alt="Godot 4.7.2">
  <a href="docs/notes/compatibility.zh.md#当前版本矩阵"><img src="https://img.shields.io/badge/versions-compatibility%20matrix-blue" alt="版本矩阵"></a>
  <img src="https://img.shields.io/badge/license-MIT-green" alt="MIT">
</p>

[English](README.md) · 简体中文

Mornlea 是一个独立的体素生存游戏。客户端、权威服务端、世界格式和二进制协议都是自研的。它不兼容 Minecraft 协议，也不读取 Minecraft 存档或 Mojang 美术资源。

本地游玩和 TCP 联机走同一条登录与模拟路径。世界和玩家的结果由服务端决定。客户端只保留镜像、预测和呈现。

当前契约版本（协议、存档 schema、engine ABI、benchmark 场景）统一列在[版本矩阵](docs/notes/compatibility.zh.md#当前版本矩阵)中。

## 功能

**世界。** 程序化地形、橡树与树苗、短草、矿石、流动的水和积雪。服务端推进固定昼夜、季节、温度和天气（晴、雨、雷暴）。天空光和方块光由客户端根据权威方块镜像推导。世界、玩家、敌对生物和被动生物都会存档。

**生存。** 挖掘与放置、带耐久的工具、个人 2×2 合成和 3×3 工作台、熔炉、箱子。可种植小麦、马铃薯和胡萝卜。饥饿、食物、氧气、生命、摔落和铁质护甲都由服务端结算。战斗包括剑、弓，以及两种敌对生物（夜行者与掷骨者）和被动的牛。按住 Shift 潜行，双击 `W` 疾跑。新玩家的初始背包是空的。世界难度为 `peaceful`、`normal` 或 `hard`。

**多人。** `mornlea-server`（`packages/engine/crates/server`）是 Rust 权威无图形 TCP 服务端：没有认证或加密，最多 8 名玩家，也没有游戏内的服务器列表。当前本地运行仅绑定回环地址。

**伙伴。** Rust 服务端最多运行四名具名伙伴，并执行他们的 `go_to`、`follow`、`mine` 和 `place` 任务。可选的 Python 服务（`packages/agent`）负责规划与台词，不能自行改写世界。

**客户端。** 桌面客户端是位于 `apps/mornlea-godot` 的 Godot + 纯 Rust（`godot-rust`）应用，由 `packages/engine/crates/godot` 和 `packages/engine/crates/client` 驱动。当前阶段面向纯 CPU 软件渲染。

## 截图

无头视觉基线，640×360。这些是入库的世界场景，不是实机录像。

| 正午地形 | 橡树林 |
| --- | --- |
| ![正午地形](testdata/visual-golden/world/terrain-noon.png) | ![橡树林](testdata/visual-golden/world/oak-grove.png) |
| 雨 | 积雪 |
| ![正午雨景](testdata/visual-golden/world/rain-noon.png) | ![积雪](testdata/visual-golden/world/snow-cover.png) |

## 环境要求

- 通过 rustup 安装的 Rust 1.97.1。版本钉在 `packages/engine/rust-toolchain.toml`。
- C/C++ 工具链。macOS 上是 Xcode Command Line Tools：

```bash
xcode-select --install
```

- Make。
- Python 3.12 和 `uv`，用于仓库审计（`packages/audit`）及可选的伙伴 Agent（`packages/agent`）。
- 桌面客户端需要 Godot 4.7.2 Standard。见 [apps/mornlea-godot/README.zh.md](apps/mornlea-godot/README.zh.md)。

## 快速开始

```bash
git clone https://github.com/chenyang-zz/mornlea.git
cd mornlea
make rust
make godot-build
```

`make rust` 构建并部署固定版本的 Rust `engine` 库。`make godot-build` 构建并校验调试版与发布版 Godot GDExtension。

## 使用

在一个终端中于本机回环地址启动 Rust 权威服务端：

```bash
rustup run 1.97.1 cargo run --locked --manifest-path packages/engine/Cargo.toml -p server --bin mornlea-server -- --serve --world worlds/rust-local --listen 127.0.0.1:25565
```

再启动 Godot 桌面客户端连接。macOS（软件渲染器）：

```bash
scripts/godot/macos-cpu.sh -- --mornlea-rust-server=127.0.0.1:25565
```

在 Linux 上使用 Mesa `llvmpipe` 启动，或用 `make godot-export-linux` 导出 Linux x86_64 发行包，见 [apps/mornlea-godot/README.zh.md](apps/mornlea-godot/README.zh.md)。更多服务端参数见 [docs/notes/lan-server.zh.md](docs/notes/lan-server.zh.md)。

### 操作

| 输入 | 动作 |
| --- | --- |
| `W` `A` `S` `D` | 移动 |
| 空格 | 跳跃；按住则在水中上浮 |
| 双击 `W` | 向前移动时疾跑 |
| 左 Shift | 潜行 |
| 鼠标 | 转动视角 |
| 按住左键 | 挖掘、近战或拉弓 |
| 按住右键 | 使用：放置、打开、翻地、进食、门、床、工作台、装备护甲 |
| `1`–`9` | 快捷栏 |
| `E` | 打开背包，或关闭当前容器 |
| `Q` | 从选中的快捷栏丢出一件物品 |
| Enter | 聊天，也用来向伙伴发送 `@名字 指令` |
| `F5` | 切换视角 |
| Esc | 关闭当前面板，或暂停 |
| `F3` | 调试面板，仅在带 `--dev` 时可用 |

背包里的点击可以整堆移动、拆分或快捷搬运。移动由服务端结算。数值、配方和伙伴指令见 [docs/notes/gameplay.zh.md](docs/notes/gameplay.zh.md)。

## 项目结构

历史 Go 工作区和过渡期 `client_legacy` crate 均已退役。当前活跃代码位于 Rust、Godot 和 Python 包中：

```text
packages/
  engine/      Rust workspace：domain、engine、world、protocol、storage、client、server、godot
  contracts/   Rust 与 Python 共用的 JSON 契约（companion-agent）
  agent/       可选的 Python 伙伴 Agent
  audit/       架构与仓库治理审计
apps/
  mornlea-godot/   Godot + 纯 Rust（godot-rust）桌面客户端
assets/
  packs/pastelcraft/   默认 Pastelcraft 材质子集与许可声明
```

Rust 负责权威服务端、协议、存储、客户端核心、Godot `godot-rust` 表现层扩展以及数值内核 `engine`（网格、光照、碰撞、射线、物理、世界生成、流体、寻路）。当前运行架构见 [docs/architecture.zh.md](docs/architecture.zh.md)，目标终态见 [docs/architecture-target.zh.md](docs/architecture-target.zh.md)。

## 文档

| 主题 | 文档 |
| --- | --- |
| 玩法 | [docs/notes/gameplay.zh.md](docs/notes/gameplay.zh.md) |
| 配置 | [docs/notes/configuration.zh.md](docs/notes/configuration.zh.md) |
| 局域网服务端 | [docs/notes/lan-server.zh.md](docs/notes/lan-server.zh.md) |
| 材质包 | [docs/texture-packs.md](docs/texture-packs.md) |
| 限制 | [docs/notes/limitations.zh.md](docs/notes/limitations.zh.md) |
| 存档与协议升级 | [docs/notes/compatibility.zh.md](docs/notes/compatibility.zh.md) |
| 视觉基线 | [docs/notes/visual-verification.zh.md](docs/notes/visual-verification.zh.md) |
| 当前架构 | [docs/architecture.zh.md](docs/architecture.zh.md) |
| 目标架构 | [docs/architecture-target.zh.md](docs/architecture-target.zh.md) |
| 已交付内容 | [docs/notes/progress.zh.md](docs/notes/progress.zh.md) |
| 文档索引 | [docs/README.zh.md](docs/README.zh.md) |

多份玩家说明是中文。

## 常用命令

| 命令 | 作用 |
| --- | --- |
| `make help` | 列出 Makefile 目标 |
| `make install-hooks` | 每次克隆后启用[本地提交前检查](docs/continuous-integration.zh.md) |
| `make check-changed` | 只运行与工作区改动相关的测试 |
| `make rust` | 构建并部署固定版本的 Rust `engine` 库 |
| `make install-rust-cache` | 启用可选的 [Rust 工作树共享缓存](docs/notes/test-quickstart.zh.md#rust-工作树共享缓存)，每个用户安装一次 |
| `make rust-cache-stats` | 查看缓存命中和磁盘占用 |
| `make godot-build` | 构建并校验调试版与发布版 Godot GDExtension |
| `make godot-check` | 无窗口加载 Godot 项目 |
| `make godot-export-linux` | 导出并验证 Linux x86_64 桌面发行包 |
| `make companion-agent-check` | Python 格式、lint、类型和单元测试 |
| `make companion-agent-integration` | 无外网的 Rust/Python 进程合同 |

[项目规范](AGENTS.md)

## 许可证

项目本身是 [MIT](LICENSE)。

内嵌的默认方块材质是 [Pastelcraft](https://modrinth.com/resourcepack/pastelcraft)（作者 XradicalD，Square Dreams）的重命名子集，同样是 MIT。署名见 [assets/packs/pastelcraft/ATTRIBUTION.md](assets/packs/pastelcraft/ATTRIBUTION.md)。没有映射的层回退到程序化材质。
