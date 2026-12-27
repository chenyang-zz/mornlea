---
doc_id: lan-server-guide
doc_revision: 2026-12-26.2
language: en
counterpart: lan-server.zh.md
---
# LAN server

[简体中文](lan-server.zh.md)

`mornlea-server` (`packages/engine/crates/server`) is the Rust headless authoritative TCP server. It has no authentication or encryption. Keep the port off the public internet. Build and run matching server and client builds; the [wire protocol](compatibility.md) uses a single unversioned layout with no version-negotiation handshake.

The legacy Go LAN server and client binaries have been retired.

## Start the Rust server locally

The Rust gameplay server currently accepts loopback addresses only. From the repository root, give it a dedicated world directory:

```sh
rustup run 1.97.1 cargo run --locked --manifest-path packages/engine/Cargo.toml -p server --bin mornlea-server -- --serve --world worlds/rust-local --listen 127.0.0.1:25565
```

Then connect using the [Godot desktop client](../../apps/mornlea-godot/README.md) with `-- --mornlea-rust-server=127.0.0.1:25565`.

## World settings and options

- `--world` selects the world directory.
- `--listen` binds a loopback socket address (`127.0.0.1:port`).
- `--config PATH` selects the [settings file](configuration.md). Otherwise the server reads the default file if present. It never writes configuration. Configured companions require a separate local Agent service and an Overworld spawn.
- Press Ctrl+C to save and stop, and wait for it to finish saving. Keep one writer per world. Back up the entire world and companion database before upgrading, and restore from a complete backup with the services stopped.
- For a bounded run, add `--max-ticks 20`. The count covers scheduled ticks. Shutdown runs one final simulation step without sending frames to clients.
- Use `--trusted-observer` only with a trusted local reader. The first TCP connection receives read-only Play frames centered on Overworld chunk `(0, 0)` without player login. Subsequent connections use normal player login.
