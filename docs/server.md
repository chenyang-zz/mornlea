# Server operations

`mornlea-server` (`crates/server`) is Mornlea's headless authoritative TCP server. It provides no authentication or encryption, supports up to 8 concurrent players, and accepts loopback listen addresses only in current builds. Keep the server off public networks, and run matching server and client builds as described in [compatibility.md](compatibility.md).

## Start the server locally

From the repository root, launch `mornlea-server` with a dedicated world directory:

```bash
rustup run 1.97.1 cargo run --locked -p server --bin mornlea-server -- \
  --serve \
  --world worlds/rust-local \
  --listen 127.0.0.1:25565
```

Connect from the [Godot desktop client](../godot/README.md) with `-- --mornlea-rust-server=127.0.0.1:25565`.

## CLI flags

In `--serve` mode (`crates/server/src/bin/mornlea-server.rs`), the binary accepts these flags:

| Flag | Required | Behavior |
| --- | --- | --- |
| `--serve` | Yes | Starts the authoritative TCP gameplay loop. |
| `--world <path>` | Yes | Sets the world save directory and creates it if absent. |
| `--listen <addr>` | Yes | Binds a loopback TCP socket such as `127.0.0.1:25565`. Non-loopback addresses are rejected. |
| `--config <path>` | No | Loads an explicit JSON settings file ([configuration.md](configuration.md)). Otherwise reads the default user config if present. Never writes configuration. |
| `--max-ticks <n>` | No | Stops after `n` scheduled ticks. Shutdown runs one final simulation step without sending frames to clients. |
| `--trusted-observer` | No | Grants the first TCP connection read-only Play frames centered on Overworld chunk `(0, 0)` without player login. Later connections use normal player login. Use only for trusted local readers. |

## Writer lease and shutdown

Keep one writer per world directory. Startup acquires an exclusive `world.lock` file lease and refuses to run when another writer holds it.

Press Ctrl+C to trigger a graceful shutdown and wait for the process to exit. Shutdown stops new chat, cancels and joins companion workers, saves final state, flushes world files, releases any companion namespace lease, and closes world storage.

Configured companions require a running local companion agent service ([configuration.md](configuration.md)) and an Overworld world spawn.

## Disposable activation and restore

Back up the entire world directory and any companion SQLite database before upgrading builds. To test an upgrade against a disposable copy with atomic rollback, use `tools/server/rust-server-opt-in.sh` (backed by `tools/server/rust-server-restore.py`):

```bash
# Validate lock, backup, and metadata without starting the server
tools/server/rust-server-opt-in.sh activate \
  --world /path/to/run/world \
  --backup /path/to/run/backup \
  --run-dir /path/to/run \
  --rust-bin target/release/mornlea-server \
  --dry-run

# Activate the managed run
tools/server/rust-server-opt-in.sh activate \
  --world /path/to/run/world \
  --backup /path/to/run/backup \
  --run-dir /path/to/run \
  --rust-bin target/release/mornlea-server

# Stop the writer and atomically restore the verified backup
tools/server/rust-server-opt-in.sh restore \
  --manifest /path/to/run/activation-manifest.json
```

Restore checks the backup identity and digest, stops the writer, atomically swaps the world directory, retains the displaced directory, and leaves the server stopped. Re-run the same restore command if interrupted.
