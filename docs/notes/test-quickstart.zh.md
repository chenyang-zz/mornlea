---
doc_id: test-quickstart
doc_revision: 2026-12-13.7
language: zh-CN
counterpart: test-quickstart.md
---
# 专项测试

[English](test-quickstart.md)

在仓库根目录运行以下命令。要运行单个用例，可向 pytest 传入节点 ID。要在一个文件里选择一组相关用例，可加 `-k`。例如，`uv run --project packages/audit --locked pytest packages/audit/tests/test_local_validation.py -k hook` 只检查提交钩子。

| 范围 | 命令 |
| --- | --- |
| 暂存区格式化和空白检查（不运行测试） | `scripts/ci/pre-commit` |
| 暂存区源码行数与模块位置 | `python3 scripts/ci/check-source.py` |
| 提交格式化 | `uv run --project packages/audit --locked pytest packages/audit/tests/test_commit_formatting.py` |
| Go 物理包 | `go test ./packages/shared/physics` |
| Rust 协议包 | `cd packages/engine && cargo test -p protocol --locked` |
| 存储编解码 | `cargo test --manifest-path packages/engine/Cargo.toml --locked -p storage` |
| 服务端持久化与还原 | `cargo test --manifest-path packages/engine/Cargo.toml --locked -p server --test persistence_failure` |
| 自分支分叉以来改动的 Go 包及其依赖方 | `make test-race-changed` |
| Rust 服务端契约 | `cargo test --manifest-path packages/engine/Cargo.toml --locked -p server --test server_contract` |
| Godot HUD（先构建调试版扩展） | `scripts/godot/godot.sh --headless --path apps/mornlea-godot --script res://tests/scripts/hud_bar_check.gd` |
| Python 规划器 | `cd packages/agent && uv run --locked pytest tests/test_planner.py` |
| 文档链接 | `uv run --project packages/audit --locked pytest packages/audit/tests/test_documentation.py::test_documentation_links` |

全新检出时，链接原生库的 Go 包依赖 `make rust` 的产物。仅运行伙伴服务的三项跨语言测试可用 `go test ./packages/server/server -run 'CrossLanguage|CompanionAgent.*Integration'`。

## 无服务端验证 Godot HUD

在使用 Mesa 的 Linux 环境中构建调试版扩展后，运行 `LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe scripts/godot/godot.sh --path apps/mornlea-godot --script res://tests/scripts/hud_preview.gd` 打开独立预览。用数字键 1–9、鼠标点击或滚轮选槽。Tab 切换扩展数据，F 交换主副手，H 镜像左右布局，M 模拟弹窗接管输入。C 切换生存、骑乘、定位、创造和旁观模式，V 切换状态效果，A 切换攻击提示位置。旁观模式下用数字键或中键打开菜单、选择并确认，滚轮跳过不可用项，第 9 格关闭。预览使用本地测试数据确认请求。自动测试时，在 `--path` 前加 `--headless`，并在末尾加 `-- --verify`。

可独立挂载 `res://features/ui/hud/canvas.tscn`。调用 `apply_hud(patch)` 时按需传入下表中的字典。省略一组表示保留当前值，传入空字典表示清除该组。任一组无效时，接口返回 false 并保留上一份完整视图。

| 分组 | 内容 |
| --- | --- |
| `inventory` | `selected` 是从零开始的槽位索引。`hotbar` 有九格，每格包含 `item`、`count` 和 `durability`。 |
| `survival` | `health`、`hunger`、`armor_points`、`oxygen` 和 `saturation_zero`。 |
| `extras` | 整组替换可选能力。`offhand` 沿用单格物品格式。`left_handed` 和 `underwater` 为布尔值。`experience` 包含 `level` 和 `progress`。`progress` 和 `attack` 均为 [0, 1] 范围内的浮点数。 |
| `vitals` | `max_health` 为 1–60，`max_air` 为正整数，`absorption` 为 0–60。可选布尔值有 `damage_cooldown`、`hardcore`、`regeneration`、`poisoned`、`withered`、`frozen`、`hunger_effect`。`mount` 包含 `health` 和 `max_health`。 |
| `context` | `mode` 取 `survival`、`creative` 或 `spectator`。`jump` 包含 `progress`、`charging`、`cooldown`。`locator` 最多 32 个标记，每个包含 `yaw`、`distance`、`pitch`、`color`。`spectator.slots` 恰好 8 项，每项为 null 或包含 `item`、`label`、`enabled`、`action`。`spectator_crosshair` 控制旁观准星。 |

`inventory.selected_name` 可覆盖选中物品名称，最多 32 个 UTF-8 字节。`extras.indicator` 默认 `crosshair`，也可选 `hotbar` 或 `off`。`attack_delay` 和 `living_target` 决定满蓄力标记。`recent_experience` 让经验条暂时优先于定位条。可选显示参数有 `gui_scale`（0 自动）、`force_unicode`、`third_person` 和 `hide_hud`。Godot 使用实际窗口尺寸，由 HUD 计算整数倍率。

订阅 `slot_requested(index)` 和 `swap_requested()` 接收请求。打开菜单时调用 `set_ui_blocked(true)`，断线或重置时调用 `clear_hud()`。若要单独运行 HUD 和挖掘反馈，调用功能宿主的 `activate_rust_catalog`，首个参数传入 `res://config/rust_feature_catalog.tres`。适配器转发已确认的物品栏与生存状态变化，通过宿主提交选槽请求。当前 Rust 会话尚未提供 `extras`、`vitals` 或 `context`。连续选槽以待确认目标为起点，选中框只跟随确认值。提交失败时调用 `reject_slot(index)`。订阅 `spectator_requested(action)` 和 `bubble_popped(volume, pitch)` 处理旁观操作和气泡音效。

[桌面主场景](../../apps/mornlea-godot/README.zh.md) 通过 `metadata/rust_entry_scene_path` 加载 Rust 快捷栏。宿主在激活目录时确定取帧方式，每步只取一次。若同一功能实现了两种帧回调，宿主只向它分发场景视图。

| 已激活的功能 | 桥接方法 | 每步网格任务数 |
| --- | --- | --- |
| 独立 HUD 与挖掘反馈 | `pull_ui_frame` | 0 |
| 场景与兼容的 HUD | `pull_scene_ui_frame` | 动态调整，最多 32 项 |
| 仅场景 | `pull_scene_frame` | 动态调整，最多 32 项 |
| 需要完整帧的类型化功能，或缺少对应 UI 方法的桥接库 | `pull_typed_frame` | 动态调整，最多 32 项 |

使用 UI 视图的功能须显式声明 `metadata/accepts_ui_frame = true`。视图包含 `session`、`input`、`player-view`、`inventory-ui` 和 `world-ui`。Rust 校验一次完整快照后，一并返回 `scene_frame` 和 `ui_frame`。宿主将两份视图的会话、帧号和已确认版本与本步回执核对，全部通过后才提交地形并更新各功能。取帧或校验失败时，宿主保留上次发布的帧，等到下一步再取帧。

调用 `set_hud_sprites(textures)` 可一次替换手动覆盖层。值支持 `Texture2D` 和 `AtlasTexture`，如 `hotbar`、`hotbar_selection`、`crosshair`、`item/1`、`heart/full`、`food/half`。每个键依次使用手动覆盖、[本地图标](../../apps/mornlea-godot/README.zh.md#本地-hud-图标)和内置图案。空字典清除手动覆盖，恢复启动时选定的图案。无效输入保留上一套完整图案。参见[图标映射](../../packages/engine/crates/godot/src/hud/paint/sprites.rs)和[面板尺寸](../../packages/engine/crates/godot/src/hud/paint/sprites/panels.rs)。

从 `packages/engine` 运行 `cargo test --locked -p godot@0.1.0 --lib -- hud::paint::sprites::`。测试临时生成图案与 JAR，覆盖版本选择、越界路径、逐图回退和叠图。单张 PNG 上限为 256 KiB，支持逻辑尺寸 1 至 4 倍的整数倍率静态图。每个 JAR 上限为 128 MiB 和 131072 个条目。版本目录超过 1024 项时需指定版本。

按[仅使用 CPU 运行](../../apps/mornlea-godot/README.zh.md#仅使用-cpu-运行)的要求，在 Linux 上使用 Mesa llvmpipe 和至少 1920 × 1080 的隔离虚拟显示器。HUD 像素检查需要帧缓冲区。启动时省略 `--headless`，并确认日志中显示 `llvmpipe`。

```bash
LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe scripts/godot/godot.sh --path apps/mornlea-godot --audio-driver Dummy --rendering-method gl_compatibility --script res://tests/scripts/hud_render_check.gd
```

检查覆盖 8 种窗口尺寸下的 72 个选框位置，以及 2 种背景下的准星反色效果。

另见[视觉比对](visual-verification.zh.md)和[本地提交检查](../continuous-integration.zh.md)。

## Rust 工作树共享缓存

在 macOS 或 Linux（arm64 或 x86-64）上，每个用户只需运行一次 `make install-rust-cache`。它会下载 [Kache 2.5.1](https://github.com/kunobi-ninja/kache/releases/tag/v2.5.1)，校验压缩包的 SHA-256，安装到 `${XDG_CACHE_HOME:-$HOME/.cache}/mornlea/rust`。安装过程不会修改全局 Cargo 配置或注册登录服务。

在包含[项目 Cargo 配置](../../.cargo/config.toml)的工作树中，`make rust` 和从仓库根目录或其子目录运行的 Cargo 命令会自动复用匹配的编译产物。各工作树应保留独立的 `CARGO_TARGET_DIR`，让并行构建各自持有锁和原生库。显式设置的 `RUSTC_WRAPPER` 优先。未安装 Kache 或设置 `KACHE_DISABLED=1` 时，项目脚本会直接调用编译器。

运行 `make rust-cache-stats` 查看缓存命中和磁盘占用。[本地缓存](../../scripts/engine/kache.toml)按 8 GiB 的容量预算淘汰旧条目。在 APFS 等支持写时复制的文件系统上，恢复的文件可以共享磁盘块，`du` 仍可能在各工作树中重复计数。其他文件系统可能需要复制文件。容量预算不包含各工作树的输出，安装时会保留已有构建结果。
