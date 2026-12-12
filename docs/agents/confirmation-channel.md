---
doc_id: confirmation-channel-guide
doc_revision: 2026-12-12.2
language: en
counterpart: confirmation-channel.zh.md
---
# Confirmation utility

[简体中文](confirmation-channel.zh.md)

[`confirm.sh`](../../scripts/agents/confirm/confirm.sh) stores JSON in `~/.mornlea/confirm` or `MORNLEA_CONFIRM_DIR`. The `none` channel keeps requests local.

```bash
cd scripts/agents/confirm
./confirm.sh ask --id demo --title "Demo" --channel none
./confirm.sh status demo
./confirm.sh list
./confirm.sh reply --id demo --action approve
./confirm.sh wait --id demo
```

`AGENT_CONFIRM_CHANNEL` defaults to `auto`. A configured Feishu channel can send requests externally. Its private `feishu.json` contains `appId`, `appSecret`, `receive.type` and `receive.id`. Keep credentials out of Git. The `discussion` channel records the request for manual delivery. External messages require authorization.
