---
doc_id: godot-client-project
language: zh-CN
counterpart: README.md
doc_revision: 2026-12-13.4
---

# Mornlea Godot 客户端

此目录是桌面客户端试点以及未来经批准全量迁移所共用的稳定 Godot 项目根目录。请在 Godot Project Manager 中直接打开此目录，不要打开仓库根目录。后续迁移阶段继续沿用该位置，避免再次搬迁场景 UID、`res://` 路径、工具链与发布身份。

## 仅使用 CPU 运行

当前阶段，Godot 与 Rust 应用只在 CPU 上运行。游戏模拟、网格准备、场景和 HUD 绘制都使用 CPU。现阶段无需适配 GPU，也不要求 GPU 调优或在实体 GPU 上进行性能测试。

在使用 Mesa 的 Linux 环境中，用 llvmpipe 在 CPU 上进行软件渲染。下方连接 Rust 服务器的命令会指定软件驱动。启动后请确认 Godot 日志中显示 `llvmpipe`。仅设置项目的 `gl_compatibility` 渲染模式无法保证使用 CPU 渲染。若运行环境没有音频设备，在 `--path` 前加上 `--audio-driver Dummy`。

测量按键输入到 HUD 确认更新的延迟时，使用 `--headless`。验证实际绘制效果时，运行 [HUD 像素检查](../../docs/notes/test-quickstart.zh.md)。

## 打开项目

项目要求 Godot 4.7.2 Standard。可先核验已钉定的官方制品元数据而不下载文件：

```bash
scripts/godot/fetch.sh --verify-only
```

以下命令在不显示前台窗口的情况下打开并导入项目：

```bash
# Linux x86_64
scripts/godot/godot.sh --headless --path apps/mornlea-godot --editor --quit-after 120

# macOS
scripts/godot/godot.sh --headless --path apps/mornlea-godot --editor --quit
```

Godot 4.7.2 的 Linux EditorHelp 文档回调可能在首次导入后的立即退出时仍未完成。限定 120 帧的导入让该回调在编辑器退出前完成。

可以通过 `MORNLEA_GODOT_BIN` 指定 Godot 4.7.2 可执行文件的绝对路径。如果官方 `/Applications/Godot.app` 安装版本与项目钉定版本一致，包装脚本也会直接使用它。

永久主场景仅使用纯 GDScript 和 Godot 内置节点。打开编辑器时，Python 与原生制品都不是前置条件。Bootstrap 会报告缺失的 Python 扩展、内嵌解释器、标准库与项目桥文件，不兼容的 Godot 或扩展描述符、检测到的桌面目标，以及精确的准备命令。此诊断路径既不会导入 Python 功能，也不会连接服务器。

当前 macOS Apple Silicon 运行时与桥接使用以下命令准备：

```bash
scripts/godot/build-python-runtime.sh --verify --offline
scripts/godot/build-extension.sh --target aarch64-apple-darwin --profile debug --verify
```

以下命令不会修改项目工作区，可分别验证两条干净状态诊断路径：

```bash
scripts/godot/openable-smoke.sh --without-native
scripts/godot/openable-smoke.sh --without-python
```

## 在主场景连接 Rust 服务器

生产目录离线打开 Rust `client_core` 并激活六项功能。准备好运行时和 GDExtension 后，在使用 Mesa 的 Linux 环境中传入服务器的数字 IP 和端口即可连接。

```bash
LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe scripts/godot/godot.sh --path apps/mornlea-godot -- --mornlea-rust-server=127.0.0.1:25565
```

省略用户参数即可离线启动，随后调用 `AppRoot.request_connect(address)` 仍使用同一个宿主。首次连接创建 `user://player.uuid`，以后登录沿用该身份。场景请求的视距为 2，每步仍限制为 64 条消息与 32 项网格任务。原生桥将准备好的近景地形提交给 Godot 的 RenderingServer。调用 `activate_catalog` 的旧试点测试需单独准备，不参与主场景运行。

桌面 HUD 将数字键 1–9、点击和滚轮选槽请求提交给 Rust 会话，收到服务端确认后才移动选中框。[HUD 测试指南](../../docs/notes/test-quickstart.zh.md) 说明了独立启动、场景与 HUD 共用快照以及旧桥接库的兼容方式。

## 本地 HUD 图标

HUD 初始化时将项目现有图案转成带有固定名称或槽位和逻辑尺寸的 RGBA8 图标。本地图标通过同一套映射替换对应图案。未指定资源、缺图、文件损坏或尺寸不匹配时，受影响的图标沿用内置图案。绘制和按键处理期间不再读盘。

在 Linux 上用自己的 Minecraft Java 版安装目录预览 HUD。将路径换成实际目录。

```bash
LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe scripts/godot/godot.sh --path apps/mornlea-godot --script res://tests/scripts/hud_preview.gd -- --minecraft-dir="$HOME/.minecraft"
```

主场景也接受 `--` 后的相同参数。HUD 只读取指定的目录。可传入含有 `assets/minecraft/textures/` 的已解包资源包，也可传入含有 `versions/<id>/<id>.jar` 的安装目录。未指定版本时，优先使用已解包的目录，否则按数字版本从高到低检查最多 16 个正式版，选择首个包含独立 HUD 图标的 JAR。追加 `--minecraft-version=<id>` 可固定版本，指定版本不可用时直接使用内置图案。

支持 `gui/sprites/hud/` 下的快捷栏、状态条、准星和攻击指示图标，以及已映射的 `item/` 和 `block/` 贴图。依赖模型的物品、没有对应贴图的物品和旧版合并图集沿用内置图案。启动日志中的 `local_sprites` 表示本地资源替换的图标槽位数。更换资源后重新打开 HUD。

请将有权使用的素材保存在仓库外。客户端只在内存中解码，不下载、不解压到磁盘，也不将本地素材加入发行包。请勿将原版资源提交到 Git。替换优先级和测试方法见 [HUD 验证指南](../../docs/notes/test-quickstart.zh.md)。

## Linux x86_64 发行单元

Linux 构建使用与 macOS 项目相同的生产功能目录。已资格验证的目标为 `x86_64-unknown-linux-gnu`，Godot 导出预设为 `Mornlea Linux x86_64`。此发行单元打包已有桌面试点功能，不代表完整游戏功能已经对齐。

导出工具在构建时使用 Go 和宿主引擎库校验生成的图集。游戏运行时加载 Rust GDExtension。

准备 Go 1.26、Rust 1.97.1、`scripts/godot/py4godot/linux-build-inputs.env` 固定的 GNU C++ 工具链，以及 `patchelf`、`binutils`、`ripgrep`、`unzip` 和 `shasum`。然后准备宿主 Rust 库、官方 Godot 编辑器及导出模板和内嵌 Python 运行时，再无窗口导出并验证生产主场景：

```bash
make rust
scripts/godot/fetch.sh --target linux-x86_64
scripts/godot/build-python-runtime.sh --verify --target x86_64-unknown-linux-gnu
make godot-build
make godot-export-linux
```

默认输出为已忽略的 `build/godot-linux/` 目录。分发时必须保留整个目录：`mornlea.x86_64`、`mornlea.pck`、Rust GDExtension和 `addons/py4godot/cpython-3.14.4-linux64/` 是一个完整单元。CPython 从文件系统中的运行时目录加载标准库，因此仅复制可执行文件和 PCK 不够。生产 Python 脚本也保留在映射的文件系统路径中，以满足 Py4Godot 的类加载契约。当前 ELF 文件要求 glibc 2.34 或更新版本，以及提供 `GLIBCXX_3.4.32` 的系统 `libstdc++`（GCC 13.2 或更新版本）。直接启动导出的可执行文件即可，无需系统 Python、`PYTHONPATH`、`LD_LIBRARY_PATH`、运行时安装器或网络下载。

Python 加载器使用 `scripts/godot/py4godot/linux-build-inputs.env` 标识的编译器构建；加载器、补丁系列、源码归档和完整运行时校验和分别固定。不同编译器或被修改的运行时会在导出前被拒绝。编辑器和模板归档依据 `scripts/godot/version.env` 进行 SHA-256 校验；Linux 编辑器摘要是在核对官方发行 SHA-512 清单后得到的。

`make godot-build` 离线使用经过校验的外部缓存构建 debug 和 release 原生文件。`make godot-export-linux` 要求这些已准备的文件，校验源码与资源闭包和生成资产，从已验证的离线缓存恢复干净的内嵌运行时并校验其摘要，再从 release 发行单元激活并关闭生产功能目录。验证要求 Bootstrap 就绪，六个活跃功能（会话、角色、桌面输入、玩家视角、UI 和世界），两个明确禁用的音频与生命周期骨架，以及 Python 干净退出。导出会重新物化被忽略的 Python 插件，因此应在没有其他 Godot 进程使用项目运行时时执行。所有自动化检查均无窗口运行。已有原生文件准备完毕时，可导出到另一个绝对路径目录：

```bash
scripts/godot/export-linux.sh --verify --output /absolute/path/mornlea-linux
```

导出器先在暂存目录中完成导出和验证，再发布替换文件。它拒绝没有自身所有权标记的非空输出目录；暂存或验证失败时保留先前已有发行单元。`distribution.env` 记录工具和运行时版本、源码提交以及是否存在本地修改。

## 资源同步

注册 atlas 的权威来源继续是 `packages/client/assets`，注册的 Noto Sans CJK 字体继续以 `packages/client/render/assets` 为权威来源。使用以下命令物化 Godot 项目内的衍生资源：

```bash
scripts/godot/sync-assets.sh
scripts/godot/sync-assets.sh --check
```

生成目录包含按材质层优先、mip 层次次优先排列的 RGBA8 atlas、注册字体及其 OFL/来源文件、保留的材质许可证记录，以及确定性清单。清单记录源 Git 树、每个输入的校验和、聚合输入校验和、atlas 布局与每个输出的校验和。不得编辑 `assets/generated/` 下的文件，也不得手工添加文件；检查器会拒绝缺失、改写、符号链接及手写内容。

## Python 开发检查

生产 Python 依赖保持为空。内嵌 CPython 运行时只包含已经通过资格验证的 Py4Godot 单元，不安装开发工具。Ruff 与 mypy 仅作为开发依赖，由 `uv.lock` 精确解析；`uv` 可以根据锁文件填充本地且被忽略的 `.venv/`，但不会修改内嵌运行时或向其中安装软件包。`typing/` 下的本地 Py4Godot 存根提供受检查接口，不导入生成的插件代码。

使用以下命令运行格式、静态检查、严格类型检查、边界 mutation tests 与源码策略检查：

```bash
scripts/godot/python-check.sh --locked
```

边界检查会拒绝导入 companion Agent、直接访问原生 ABI 或动态库、从 Python 发起网络操作、运行时安装器、进程执行、不受控动态导入，以及非英文源码注释。

## Python 功能宿主契约

Bootstrap 完成依赖交接后，由 `app/host/app_root.py` 与 `app/host/feature_host.py` 负责目录规划和功能生命周期。`config/feature_catalog.tres` 是显式白名单，它直接列出粗粒度 `feature.tres` 清单，而不会扫描目录。每份清单声明 Host 协议 `1.0`、一个项目内入口场景、稳定依赖、带版本的桥接功能族要求、必需或可选失败语义、预算等级与重置策略。

生命周期顺序是确定的：验证目录、按排序后的依赖顺序实例化、验证 Python 功能、注入唯一的类型化 Godot 桥接服务、按 epoch 激活、重置，并按反序停用。不兼容或启动失败的必需功能会终止装配并释放此前已激活的功能；可选功能会以可观察结果被禁用，其依赖者不能越过该状态静默启动。功能脚本不会导入同级项目模块，也不会动态发现实现；Godot 资源路径承担有界组合，同时隔离解释器继续确保项目目录不进入 `sys.path`。

使用以下命令运行内嵌 Python 契约、增量扩展与原生桥集成检查：

```bash
scripts/godot/feature-contract-check.sh
scripts/godot/feature-contract-check.sh --extensibility-probe
scripts/godot/feature-contract-check.sh --bridge-integration
```

## 转录地形检查

世界功能的原生地形管线（紧凑 quad 解码、网格预备 worker、RenderingServer RID 表与每帧预算）通过一个无头检查端到端验证：检查把确定性的地形场景回放进真实的试点会话。转录助手（`packages/client/cmd/mornlea-godot-transcripts`）在回环地址上提供 `testdata/godot-pilot/transcripts/terrain/` 下的场景：第一轮发布初始区块快照、方块增量、区块遗忘与断开；第二轮模拟重新进入世界。检查场景激活生产目录、经会话功能连接，并在每个阶段后断言桥的结构化地形摘要，包括遗忘与断开/重置后没有残留区段。运行方式：

```bash
make godot-terrain-check
```

## 专用服务器地形冒烟

同一条地形链还会面向真实权威服务器（而非转录）再验证一次。冒烟门禁（`scripts/godot/terrain-smoke.sh`）把 `mornlea-server` 构建到一次性临时目录，在确定性的回环端口上启动它，并把世界、配置与日志全部落在临时路径中，确保不触碰仓库存档；等待其启动日志行后运行无头冒烟场景。该场景激活生产目录，让试点登录真实服务器，等待与转录检查初始快照相同的加载判据（确认会话阶段 Play 且结构化地形摘要中至少存在一个存活区段），随后运行固定的 300 帧预算，并在加载判据达成后对任何地形错误字大声失败，最后证明干净关闭不残留任何区段。门禁断言成功标记，要求服务器经 SIGTERM 干净退出，并通过退出 trap 回收全部子进程并核验无幸存者。运行方式：

```bash
scripts/godot/terrain-smoke.sh
```

## 架构边界

Godot 只负责桌面窗口、键盘鼠标采集、呈现、试点 UI 与 Godot 资源生命周期。Rust client_core 负责 Godot 主场景的协议 v45 会话、镜像、预测、语义帧状态与有界网络处理。网格、光照、碰撞、射线检测和物理由 engine ABI v11 中的数值实现继续负责。服务器仍是世界与玩家状态的唯一权威来源。

未来功能通过同一根目录中的粗粒度 `features/`、`platform/desktop/`、`config/` 与唯一 `addons/mornlea_bridge/` 边界扩展。Bootstrap 必须保持与具体功能无关。移动端、Web、主机、触摸、传感器和移动生命周期支持均不属于本项目范围。

编辑器缓存和原生桥接二进制会被忽略；Godot 生成脚本与着色器 `.uid` 伴随文件后应纳入版本控制。

## Rust 核心验证

[F3 完成证据](../../openspec/changes/rust-client-core/completion-handoff.md) 记录已接受源码 `2cea2020091168ea5a6845517bc49ccbdbae0268`、真实 Memory/TCP 集成、100 次原生会话进程和完整 Darwin arm64 Python/导出矩阵。这份历史验证记录早于上文的主场景接入。

在已验证的 Darwin arm64 环境中，授权无窗口运行后执行：

```bash
scripts/godot/smoke.sh --core rust --exercise-session --iterations 100
```

该命令重建原生 Rust 客户端，启动临时本机 Rust 服务端，并逐次启动 Godot。
每个进程检查十类数据和真实地形资源，提交输入，重置重连，保留旧帧，最后先释放
Python 消费者再关闭 Rust 核心。源码和制品身份、每次日志及服务端统计保存在
`/private/tmp/mornlea-rust-session-smoke.*`；沙箱只放行该服务端的 IPv4 回环端口。
测试探针不进入普通构建。

Darwin Python 衍生版同时重建加载器与原生主库，修复 NIL 空值转换。独立钉定的
Linux 试点保留先前衍生版；Linux Rust 原生传值需要单独重建主库并验证。
切回试点时，先调用 `deactivate_features` 并确认 Rust 关闭成功，再通过
`activate_catalog` 选择现有试点目录。关闭失败时保留所有权，显式重试成功前禁止
新激活。验证命令不改变生产目录的选择。
