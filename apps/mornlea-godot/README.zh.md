---
doc_id: godot-client-project
language: zh-CN
counterpart: README.md
doc_revision: 2026-12-26.2
---

# Mornlea Godot 客户端

此目录是桌面客户端试点以及未来经批准全量迁移所共用的稳定 Godot 项目根目录。请在 Godot Project Manager 中直接打开此目录，不要打开仓库根目录。后续迁移阶段继续沿用该位置，避免再次搬迁场景 UID、`res://` 路径、工具链与发布身份。

## 仅使用 CPU 运行

当前阶段，Godot 与 Rust 应用只在 CPU 上运行。游戏模拟、网格准备、场景和 HUD 绘制都使用 CPU。现阶段无需适配 GPU，也不要求 GPU 调优或在实体 GPU 上进行性能测试。

在 macOS（`Apple Software Renderer`）和 Linux（`llvmpipe`）上，客户端检测到软件渲染器后，会按视口分辨率绘制不透明地形和镂空植物。Godot 根据同一份深度数据绘制水面、角色和挖掘裂纹。相机、视口、光照和可见几何体都没有变化时，客户端会复用地形图像。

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

永久主场景仅使用纯 GDScript（`app/bootstrap/bootstrap.gd`、`app/bootstrap/setup_required.gd`）和 Godot 内置节点。打开编辑器时，原生制品不是前置条件。Bootstrap 会报告缺失的项目桥文件、不兼容的 Godot 或扩展描述符、检测到的桌面目标，以及精确的准备命令。此诊断路径既不会加载 `app/host/app_root.tscn`，也不会连接服务器。

构建并校验 macOS Apple Silicon 的 Rust GDExtension（`packages/engine/crates/godot`）：

```bash
scripts/godot/build-extension.sh --target aarch64-apple-darwin --profile debug --verify
```

以下命令不会修改项目工作区，可验证无原生库时的干净状态诊断路径：

```bash
scripts/godot/openable-smoke.sh --without-native
```

## 在主场景连接 Rust 服务器

在 macOS 上，先按上文构建 debug GDExtension 并导入项目；release 校验需要检查 debug 库槽位。下方启动脚本在屏幕 0 打开 800 × 450 窗口。脚本用 Apple clang 临时编译 OpenGL 渲染器选择工具，只在本次 Godot 进程中加载。标准编辑器在临时项目副本中使用发布版桥接库。启动日志应显示 `Apple Software Renderer`。

```bash
scripts/godot/build-extension.sh --profile release --verify
scripts/godot/macos-cpu.sh -- --mornlea-rust-server=127.0.0.1:25565
```

生产目录离线打开 Rust `client` 并激活六项功能。构建好 GDExtension 后，在使用 Mesa 的 Linux 环境中传入服务器的数字 IP 和端口即可连接。

```bash
LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe scripts/godot/godot.sh --path apps/mornlea-godot -- --mornlea-rust-server=127.0.0.1:25565
```

省略用户参数即可离线启动，随后调用 `AppRoot.request_connect(address)` 仍使用同一个宿主。首次连接创建 `user://player.uuid`，以后登录沿用该身份。

场景请求的视距为 2。每次 `step` 都需要 `messages`、`meshes` 和 `far_terrain` 三个字段。宿主最多请求处理 64 条消息和 32 项网格任务。纯 Rust 场景与 HUD 功能直接在 `packages/engine/crates/godot` 内消费一份已校验的 `PresentationFrame`，只准备近景地形。仅有 HUD 的目录不请求网格任务。只有调用 `apply_typed_frame` 的验证探针才将 `far_terrain` 设为 `true`。更新宿主时需同步重新构建原生桥。

桌面 HUD 将数字键 1–9、点击和滚轮选槽请求提交给 Rust 会话，收到服务端确认后才移动选中框。[HUD 测试指南](../../docs/notes/test-quickstart.zh.md) 说明了独立启动、场景与 HUD 共用快照以及旧桥接库的兼容方式。

## Linux x86_64 发行单元

Linux 构建使用与 macOS 项目相同的生产功能目录。已资格验证的目标为 `x86_64-unknown-linux-gnu`，Godot 导出预设为 `Mornlea Linux x86_64`。此发行单元打包已有桌面试点功能，不代表完整游戏功能已经对齐。

导出工具在构建时使用 Go 和宿主引擎库校验生成的图集。游戏运行时只加载单个 Rust GDExtension（`libmornlea_godot.so`）。

准备 Go 1.26、Rust 1.97.1、`patchelf`、`binutils`、`ripgrep`、`unzip` 和 `shasum`。然后准备宿主 Rust 库以及官方 Godot 编辑器与导出模板，再无窗口导出并验证生产主场景：

```bash
make rust
scripts/godot/fetch.sh --target linux-x86_64
make godot-build
make godot-export-linux
```

默认输出为已忽略的 `build/godot-linux/` 目录。分发时必须保留整个目录：`mornlea.x86_64`、`mornlea.pck` 与 Rust GDExtension（`libmornlea_godot.so`）是一个完整单元。当前 ELF 文件要求 glibc 2.34 或更新版本，以及提供 `GLIBCXX_3.4.32` 的系统 `libstdc++`（GCC 13.2 或更新版本）。直接启动导出的可执行文件即可，无需系统 Python、内嵌 Python、`LD_LIBRARY_PATH`、运行时安装器或网络下载。

编辑器和模板归档依据 `scripts/godot/version.env` 进行 SHA-256 校验。Linux 编辑器摘要是在核对官方发行 SHA-512 清单后得到的。

`make godot-build` 构建 debug 和 release 版 Rust GDExtension 产物。`make godot-export-linux` 要求这些已准备的文件，校验源码与资源闭包和生成资产，再从 release 发行单元激活并关闭生产功能目录。验证要求 Bootstrap 就绪（`host=rust session=host-owned`），六个活跃功能（会话、角色、桌面输入、玩家视角、UI 和世界），两个明确禁用的音频与生命周期骨架，以及宿主与 Rust 的干净退出。所有自动化检查均无窗口运行。已有原生文件准备完毕时，可导出到另一个绝对路径目录：

```bash
scripts/godot/export-linux.sh --verify --output /absolute/path/mornlea-linux
```

导出器先在暂存目录中完成导出和验证，再发布替换文件。它拒绝没有自身所有权标记的非空输出目录；暂存或验证失败时保留先前已有发行单元。`distribution.env` 记录工具和运行时版本、源码提交以及是否存在本地修改。

## 资源同步

`apps/mornlea-godot/assets/generated` 保存受跟踪的 RGBA8 地形 atlas、注册的 Noto Sans CJK 字体、许可证与来源记录，以及确定性清单 `manifest.json`。使用以下命令校验或物化副本：

```bash
scripts/godot/sync-assets.sh
scripts/godot/sync-assets.sh --check
```

检查器验证按材质层优先、mip 层次次优先排列的 RGBA8 atlas 布局、字体 `.import` 侧车、保留的材质许可证记录、每个文件的 SHA-256 摘要以及聚合输出校验和。不得在 `assets/generated/` 下手工添加文件；检查器会拒绝缺失、改写、符号链接及未声明文件。

## Rust 宿主与工程检查

宿主编排与表现功能均使用纯 Rust（`godot-rust` 0.5.5）实现，位于 `packages/engine/crates/godot/src/host/` 与 `packages/engine/crates/godot/src/features/`。`apps/mornlea-godot/` 内在结构门禁层面禁止任何内嵌 Python（`*.py`、`*.pyi`、`addons/py4godot`），生产 GDScript 仅限于 `app/bootstrap/bootstrap.gd` 与 `app/bootstrap/setup_required.gd`。

使用以下命令运行工程闭包、脚本归属、仅桌面端夹具校验、Rust 单元与集成测试以及重复生命周期冒烟检查：

```bash
scripts/godot/validate-project.sh
scripts/godot/validate-project.sh --desktop-only-fixtures
scripts/godot/validate-project.sh --script-ownership
cargo test --manifest-path packages/engine/Cargo.toml -p godot@0.1.0 --locked
scripts/godot/smoke.sh --iterations 10 --isolated
```

## Rust 功能宿主契约

Bootstrap 完成依赖交接后，由 `MornleaAppRoot` 与 `MornleaFeatureHost`（位于 `packages/engine/crates/godot/src/host/`）负责目录规划和功能生命周期。`config/feature_catalog.tres` 是显式白名单，它直接列出粗粒度 `feature.tres` 清单，而不会扫描目录。每份清单声明 Host 协议 `1.0`、一个项目内入口场景、稳定依赖、带版本的桥接功能族要求、必需或可选失败语义、预算等级与重置策略。

生命周期顺序是确定的：验证目录、按排序后的依赖顺序实例化、校验每个功能节点、绑定 crate 内部的 `MornleaClientBridge`、按 epoch 激活、重置，并按反序停用。不兼容或启动失败的必需功能会终止装配并释放此前已激活的功能；可选功能会以可观察结果被禁用，其依赖者不能越过该状态静默启动。

## 架构边界

Godot 只负责桌面窗口、键盘鼠标采集、呈现、试点 UI 与 Godot 资源生命周期。Rust `client` 负责 Godot 主场景的线上协议会话、镜像、预测、语义帧状态与有界网络处理。Rust `godot`（`packages/engine/crates/godot`）将 `client` 适配至 Godot，并通过 `godot-rust` 实现宿主与功能表现节点。网格、光照、碰撞、射线检测和物理由 engine ABI v11 中的数值实现继续负责。服务器仍是世界与玩家状态的唯一权威来源。

未来功能通过同一根目录中的粗粒度 `features/`、`platform/desktop/`、`config/` 与唯一 `addons/mornlea_bridge/` 边界扩展。Bootstrap 必须保持与具体功能无关。移动端、Web、主机、触摸、传感器、移动生命周期以及内嵌 Python 支持均不属于本项目范围。

编辑器缓存和原生桥接二进制会被忽略；Godot 生成脚本与着色器 `.uid` 伴随文件后应纳入版本控制。

## Rust 核心验证

[F3 完成证据](../../openspec/changes/rust-client-core/completion-handoff.md) 记录已接受源码 `2cea2020091168ea5a6845517bc49ccbdbae0268`、真实 Memory/TCP 集成与 100 次原生会话进程。这份历史验证记录早于上文的主场景接入和内嵌 Python 退场。

在已验证的 Darwin arm64 环境中，授权无窗口运行后执行：

```bash
scripts/godot/smoke.sh --core rust --exercise-session --iterations 100
```

该命令以 `runtime-qualification` 特性重建原生 Rust 客户端，启动临时本机 Rust 服务端，并逐次启动 Godot。每个进程检查十类数据和真实地形资源，演练挖掘覆盖层预热与裂纹阶段切换，提交输入，重置重连，保留只读旧帧，最后先释放消费者再关闭 Rust 核心。源码和制品身份、每次日志及服务端统计保存在 `/private/tmp/mornlea-rust-session-smoke.*`；沙箱只放行该服务端的 IPv4 回环端口。测试探针不进入普通构建。

重新激活目录前，先调用 `deactivate_features` 并确认 Rust 核心关闭成功。关闭失败时保留退出所有权，显式重试成功前禁止新激活。
