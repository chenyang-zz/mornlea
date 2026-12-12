---
doc_id: confirmation-channel-guide
doc_revision: 2026-12-12.2
language: zh-CN
counterpart: confirmation-channel.md
---
# 确认工具

[English](confirmation-channel.md)

[`confirm.sh`](../../scripts/agents/confirm/confirm.sh) 把 JSON 存在 `~/.mornlea/confirm` 或 `MORNLEA_CONFIRM_DIR` 指定的位置。使用 `none` 通道只在本机记录。

```bash
cd scripts/agents/confirm
./confirm.sh ask --id demo --title "Demo" --channel none
./confirm.sh status demo
./confirm.sh list
./confirm.sh reply --id demo --action approve
./confirm.sh wait --id demo
```

`AGENT_CONFIRM_CHANNEL` 默认为 `auto`。已配置的飞书通道可能发送外部通知。私有的 `feishu.json` 含 `appId`、`appSecret`、`receive.type` 和 `receive.id`，凭据请勿入库。`discussion` 通道只记录待手动发送的请求。对外发送消息需获得授权。
