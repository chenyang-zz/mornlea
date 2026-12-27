---
doc_id: lan-server-guide
doc_revision: 2026-12-26.2
language: zh-CN
counterpart: lan-server.md
---
# 局域网服务端

[English](lan-server.md)

`mornlea-server`（`packages/engine/crates/server`）是 Rust 无图形权威 TCP 服务端。连接没有认证或加密，请勿向公网开放端口。请使用配套构建的服务端和客户端；[线上协议](compatibility.zh.md)只保留单一无版本号布局，不提供版本协商握手。

历史 Go 局域网服务端与客户端二进制均已退役。

## 在本机启动 Rust 服务端

Rust 游戏服务端当前仅接受回环地址。请在仓库根目录运行以下命令，并指定独立的世界目录：

```sh
rustup run 1.97.1 cargo run --locked --manifest-path packages/engine/Cargo.toml -p server --bin mornlea-server -- --serve --world worlds/rust-local --listen 127.0.0.1:25565
```

再使用 [Godot 桌面客户端](../../apps/mornlea-godot/README.zh.md) 传入 `-- --mornlea-rust-server=127.0.0.1:25565` 连接。

## 世界设置与参数

- `--world` 指定世界目录。
- `--listen` 绑定回环监听地址（`127.0.0.1:port`）。
- `--config PATH` 指定[配置文件](configuration.zh.md)。省略时，服务端会读取已有的默认配置文件，且只读不写。启用同伴需要另外运行本机 Agent 服务，且世界出生点必须位于主世界。
- 按 Ctrl+C 保存并停服，并等待写盘完成。同一世界只能有一个写入进程。升级前备份整个世界目录和伙伴数据库，恢复完整备份时保持服务关闭。
- 临时试跑可加 `--max-ticks 20`，它只统计按时钟执行的模拟步数。停服时还会执行一次最终结算，客户端不会收到这一步的更新。
- 仅在本机有可信读取程序时使用 `--trusted-observer`。首个 TCP 连接跳过玩家登录，接收以主世界区块 `(0, 0)` 为中心的只读 Play 帧。后续连接正常登录。
