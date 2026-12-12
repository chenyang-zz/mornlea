---
doc_id: limitations-guide
doc_revision: 2026-12-12.2
language: zh-CN
counterpart: limitations.md
---
# 当前限制

[English](limitations.md)

- **平台**　默认图形客户端运行在 macOS 上。Linux amd64 构建提供无图形服务端。Godot 桌面端仍为[可选试验版](progress.zh.md)。
- **桌面交互**　默认桌面客户端可放置门和床。[当前输入处理](../../packages/client/cmd/mornlea/app/app_input.go)尚未接通开关门、上床睡觉、用桶取放水和放置火把。
- **联机**　[局域网服务端](lan-server.zh.md)最多支持八人，没有认证、加密或服务器浏览器。连接需指定地址并使用兼容的[协议](compatibility.zh.md)。
- **世界**　已有区块保留存档内容。修改种子不会重新生成现有世界。回退旧版本可能需要恢复升级前的备份。
- **伙伴**　[可选服务](configuration.zh.md)在服务端主机上独立运行。同一世界最多四个伙伴，伙伴服务无权直接写入世界。
- **画面**　[视觉比对](visual-verification.zh.md)覆盖指定的世界和界面场景。动作片段需人工查看，GPU 图像依赖可用的图形后端。
