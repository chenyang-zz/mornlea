---
doc_id: agent-orchestration-guide
doc_revision: 2026-12-12.2
language: zh-CN
counterpart: README.md
---
# 开发辅助工具

[English](README.md)

- `make agent-dashboard` 启动[本地看板](../notes/agent-dashboard.md)。
- `python3 scripts/agents/refresh-discussion.py` 把[功能清单](../feature-backlog.md)按状态输出到终端。加上 `--update` 会写入 GitHub。
- `make agent-planner` 把[规划提示词](planner-prompt.md)传给 `AGENT_TOOL` 选择的命令行工具。启动器默认关闭权限询问，使用前请查看[参数](../../scripts/agents/run-agent.sh)。
- [确认工具](confirmation-channel.zh.md)在本地保存请求和回复，可选用外部通知。
