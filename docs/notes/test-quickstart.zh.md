---
doc_id: test-quickstart
doc_revision: 2026-12-12.2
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
| 全部 Go 模块 | `make test-race` |
| Rust 工作区 | `make rust-check` |
| WebView | `make frontend-check` |
| Python 伙伴服务 | `make companion-agent-check` |
| Go 与 Python 集成 | `make companion-agent-integration` |
| 架构和文档 | `make archcheck` |

仅运行伙伴服务的三项跨语言测试可用 `go test ./packages/server/server -run 'CrossLanguage|CompanionAgent.*Integration'`。

另见[视觉比对](visual-verification.zh.md)和[本地提交检查](../continuous-integration.zh.md)。
