---
doc_id: test-quickstart
doc_revision: 2026-12-12.3
language: zh-CN
counterpart: test-quickstart.md
---
# 专项测试

[English](test-quickstart.md)

在仓库根目录执行。全新检出时，链接原生库的 Go 包依赖 `make rust` 的产物。

| 范围 | 命令 |
| --- | --- |
| 存储 | `go test -race ./packages/server/storage/...` |
| 变更的 Go 包及其依赖方 | `make test-race-changed` |
| Go 物理包 | `go test ./packages/shared/physics` |
| Rust 协议包 | `cd packages/engine && cargo test -p mornlea_protocol --locked` |
| WebView | `make frontend-check` |
| Python 伙伴服务 | `make companion-agent-check` |
| Go 与 Python 集成 | `make companion-agent-integration` |
| 提交格式化 | `uv run --project packages/audit --locked pytest packages/audit/tests/test_commit_formatting.py` |

仅运行伙伴服务的三项跨语言测试可用 `go test ./packages/server/server -run 'CrossLanguage|CompanionAgent.*Integration'`。

另见[视觉比对](visual-verification.zh.md)和[本地提交检查](../continuous-integration.zh.md)。
