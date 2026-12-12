---
doc_id: agent-orchestration-guide
doc_revision: 2026-12-12.2
language: en
counterpart: README.zh.md
---
# Optional developer tools

[简体中文](README.zh.md)

- `make agent-dashboard` starts the [local dashboard](../notes/agent-dashboard.md).
- `python3 scripts/agents/refresh-discussion.py` renders the [backlog](../feature-backlog.md) by status to stdout. The separate `--update` flag writes to GitHub.
- `make agent-planner` sends the [planning prompt](planner-prompt.md) to a CLI selected by `AGENT_TOOL`. The launcher disables permission prompts by default. Review [its options](../../scripts/agents/run-agent.sh) before use.
- The [confirmation utility](confirmation-channel.md) stores requests and replies locally and supports optional notifications.
