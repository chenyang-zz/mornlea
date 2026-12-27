---
doc_id: limitations-guide
doc_revision: 2026-12-26.1
language: zh-CN
counterpart: limitations.md
---
# 当前限制

[English](limitations.md)

- **平台**　Godot 桌面端（`apps/mornlea-godot/`）仅面向 macOS、Windows 和 Linux 桌面平台，当前阶段运行在纯 CPU 软件渲染模式。Rust 无图形服务端（`packages/engine/crates/server`）当前仅接受回环地址。见[开发进展](progress.zh.md)。
- **桌面交互**　Godot 桌面端各功能的交互覆盖仍在持续补齐，部分生存操作（如开关门、上床睡觉、用桶取放水或放置火把）尚未全部接通到桌面输入路径。
- **联机**　[局域网服务端](lan-server.zh.md)最多支持八人，没有认证、加密或服务器浏览器。连接需指定地址并使用兼容的[协议](compatibility.zh.md)。
- **世界**　已有区块保留存档内容。修改种子不会重新生成现有世界。回退旧版本可能需要恢复升级前的备份。
- **伙伴**　[可选服务](configuration.zh.md)在服务端主机上独立运行。同一世界最多四个伙伴，伙伴服务无权直接写入世界。
- **画面**　[视觉比对](visual-verification.zh.md)覆盖指定的世界和界面场景。动作片段需人工查看，GPU 图像依赖可用的图形后端。
