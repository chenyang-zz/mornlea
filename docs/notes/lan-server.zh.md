---
doc_id: lan-server-guide
doc_revision: 2026-12-12.2
language: zh-CN
counterpart: lan-server.md
---
# 局域网服务端

[English](lan-server.md)

`mornlea-server` 通过 TCP 在可信局域网内运行。连接没有认证或加密，请勿向公网开放端口。服务端和客户端应使用配套版本。[协议版本](compatibility.zh.md)不一致时，握手会失败。

## 启动与连接

在仓库根目录启动无图形服务端。示例监听所有网卡。仅在本机测试时使用 `--listen 127.0.0.1:25565`。

```sh
make rust
go run ./packages/server/cmd/mornlea-server --listen :25565 --world worlds/lan --seed 42 --max-players 8
```

在 macOS 客户端将示例地址替换为服务端的局域网地址。

```sh
go run ./packages/client/cmd/mornlea --connect 192.168.1.10:25565 --name Chen
```

Linux amd64 可用 `make build-linux-server` 构建无图形服务端。部署时保留可执行文件和配套的原生引擎库。

## 世界设置

- `--max-players` 接受 1 到 8，默认 8。
- `--world` 默认为 `worlds/default`。种子只影响新世界。`--difficulty` 接受 `normal`、`peaceful` 或 `hard`。省略时沿用存档难度，新世界默认为 `normal`。
- `--config` 指定[配置文件](configuration.zh.md)。客户端物理与模拟参数应与服务端一致。启用伙伴时需另外运行本机 Agent 服务。
- 用 Ctrl+C 停服并等待保存完成。同一世界只能有一个写入进程。升级前备份整个世界目录和伙伴数据库。恢复完整备份时保持服务关闭。
