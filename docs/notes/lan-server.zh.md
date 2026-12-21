---
doc_id: lan-server-guide
doc_revision: 2026-12-21.1
language: zh-CN
counterpart: lan-server.md
---
# 局域网服务端

[English](lan-server.md)

`mornlea-server` 通过 TCP 在可信局域网内运行。连接没有认证或加密，请勿向公网开放端口。请使用配套构建的服务端和客户端；[线上协议](compatibility.zh.md)只保留单一无版本号布局，不提供版本协商握手。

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

## 在本机试用 Rust 服务端

局域网联机默认仍使用 Go 服务端。Rust 游戏服务端仅接受回环地址。请在仓库根目录运行以下命令，并使用单独的世界目录。

```sh
rustup run 1.97.1 cargo run --locked --manifest-path packages/engine/Cargo.toml -p mornlea_server --bin mornlea-server -- --serve --world worlds/rust-local --listen 127.0.0.1:25565
```

可用 `--config PATH` 指定配置文件。省略时，服务端会读取已有的默认配置文件。服务端只读配置。启用同伴需要运行 Agent 服务，且世界出生点必须位于主世界。

按 Ctrl+C 保存并停服。临时试跑可加 `--max-ticks 20`，它只统计按时钟执行的模拟步数。停服时还会执行一次最终结算，客户端不会收到这一步的更新。

仅在本机有可信读取程序时使用 `--trusted-observer`。首个 TCP 连接跳过玩家登录，接收以主世界区块 `(0, 0)` 为中心的只读 Play 帧。后续连接正常登录。
