---
doc_id: lan-server-guide
doc_revision: 2026-12-21.1
language: en
counterpart: lan-server.zh.md
---
# LAN server

[简体中文](lan-server.zh.md)

`mornlea-server` hosts a world over TCP on a trusted LAN. It has no authentication or encryption. Keep the port off the public internet. Build and run matching server and client builds; the [wire protocol](compatibility.md) uses a single unversioned layout with no version-negotiation handshake.

## Start and connect

From the repository root, start the headless server. The example listens on all interfaces. Use `--listen 127.0.0.1:25565` for local testing only.

```sh
make rust
go run ./packages/server/cmd/mornlea-server --listen :25565 --world worlds/lan --seed 42 --max-players 8
```

On a macOS client, replace the address with the server's LAN address.

```sh
go run ./packages/client/cmd/mornlea --connect 192.168.1.10:25565 --name Chen
```

For Linux amd64, `make build-linux-server` produces the headless bundle. Keep the executable with its native engine library.

## World settings

- `--max-players` accepts 1 through 8. The default is 8.
- `--world` defaults to `worlds/default`. The seed affects new worlds only. `--difficulty` accepts `normal`, `peaceful` or `hard`. Omitting it preserves saved difficulty and uses `normal` for new worlds.
- `--config` selects the [settings file](configuration.md). Match client physics and simulation values to the server. Optional companions require a separate local Agent service.
- Stop the server with Ctrl+C and wait for it to finish saving. Keep one writer per world. Back up the entire world and companion database before upgrading. Restore from a complete backup with the services stopped.

## Try the Rust server locally

The Go server remains the default for LAN play. The opt-in Rust gameplay server accepts loopback addresses only. From the repository root, give it a separate world directory.

```sh
rustup run 1.97.1 cargo run --locked --manifest-path packages/engine/Cargo.toml -p mornlea_server --bin mornlea-server -- --serve --world worlds/rust-local --listen 127.0.0.1:25565
```

Use `--config PATH` to select a settings file. Otherwise the server reads the default file if present. It never writes configuration. Configured companions require an Agent service and an Overworld spawn.

Press Ctrl+C to save and stop. For a bounded run, add `--max-ticks 20`. The count covers scheduled ticks. Shutdown runs one final simulation step without sending frames to clients.

Use `--trusted-observer` only with a trusted local reader. The first TCP connection receives read-only Play frames centered on Overworld chunk `(0, 0)` without player login. Subsequent connections use normal player login.
