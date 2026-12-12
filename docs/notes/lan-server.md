---
doc_id: lan-server-guide
doc_revision: 2026-12-12.2
language: en
counterpart: lan-server.zh.md
---
# LAN server

[简体中文](lan-server.zh.md)

`mornlea-server` hosts a world over TCP on a trusted LAN. It has no authentication or encryption. Keep the port off the public internet. Use matching server and client builds. The handshake rejects incompatible [protocol versions](compatibility.md).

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
