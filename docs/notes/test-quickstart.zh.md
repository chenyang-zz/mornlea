---
doc_id: test-quickstart
doc_revision: 2026-12-13.3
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
| Python 规划器 | `cd packages/agent && uv run --locked pytest tests/test_planner.py` |
| 文档链接 | `uv run --project packages/audit --locked pytest packages/audit/tests/test_documentation.py::test_documentation_links` |

全新检出时，链接原生库的 Go 包依赖 `make rust` 的产物。仅运行伙伴服务的三项跨语言测试可用 `go test ./packages/server/server -run 'CrossLanguage|CompanionAgent.*Integration'`。

另见[视觉比对](visual-verification.zh.md)和[本地提交检查](../continuous-integration.zh.md)。

## Rust 工作树共享缓存

在 macOS 或 Linux（arm64 或 x86-64）上，每个用户只需运行一次 `make install-rust-cache`。它会下载 [Kache 2.5.1](https://github.com/kunobi-ninja/kache/releases/tag/v2.5.1)，校验压缩包的 SHA-256，安装到 `${XDG_CACHE_HOME:-$HOME/.cache}/mornlea/rust`。安装过程不会修改全局 Cargo 配置或注册登录服务。

在包含[项目 Cargo 配置](../../.cargo/config.toml)的工作树中，`make rust` 和从仓库根目录或其子目录运行的 Cargo 命令会自动复用匹配的编译产物。各工作树应保留独立的 `CARGO_TARGET_DIR`，让并行构建各自持有锁和原生库。显式设置的 `RUSTC_WRAPPER` 优先。未安装 Kache 或设置 `KACHE_DISABLED=1` 时，项目脚本会直接调用编译器。

运行 `make rust-cache-stats` 查看缓存命中和磁盘占用。[本地缓存](../../scripts/engine/kache.toml)按 8 GiB 的容量预算淘汰旧条目。在 APFS 等支持写时复制的文件系统上，恢复的文件可以共享磁盘块，`du` 仍可能在各工作树中重复计数。其他文件系统可能需要复制文件。容量预算不包含各工作树的输出，安装时会保留已有构建结果。
