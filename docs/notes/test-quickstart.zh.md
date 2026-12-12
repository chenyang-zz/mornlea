---
doc_id: test-quickstart
doc_revision: 2026-12-13.1
language: zh-CN
counterpart: test-quickstart.md
---
# 专项测试

[English](test-quickstart.md)

在仓库根目录运行 `make check-changed`。要运行单个用例，可向 pytest 传入节点 ID。要在一个文件里选择一组相关用例，可加 `-k`。例如，`uv run --project packages/audit --locked pytest packages/audit/tests/test_local_validation.py -k hook` 只检查提交钩子。

| 范围 | 命令 |
| --- | --- |
| 暂存区空白字符和源码检查（不运行测试） | `scripts/ci/pre-commit` |
| 存储编解码 | `cargo test --manifest-path packages/engine/Cargo.toml --locked -p storage` |
| 服务端持久化与还原 | `cargo test --manifest-path packages/engine/Cargo.toml --locked -p server --test persistence_failure` |
| 自分支分叉以来改动的 Go 包及其依赖方 | `make test-race-changed` |
| Rust 服务端契约 | `cargo test --manifest-path packages/engine/Cargo.toml --locked -p server --test server_contract` |
| Python 规划器 | `cd packages/agent && uv run --locked pytest tests/test_planner.py` |
| 文档链接 | `uv run --project packages/audit --locked pytest packages/audit/tests/test_documentation.py::test_documentation_links` |

全新检出时，链接原生库的 Go 包依赖 `make rust` 的产物。仅运行伙伴服务的三项跨语言测试可用 `go test ./packages/server/server -run 'CrossLanguage|CompanionAgent.*Integration'`。

另见[视觉比对](visual-verification.zh.md)和[本地提交检查](../continuous-integration.zh.md)。
