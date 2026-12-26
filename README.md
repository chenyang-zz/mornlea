# Mornlea

<p align="center">
  <img src="https://img.shields.io/badge/Rust-1.97.1-f74c00" alt="Rust 1.97.1">
  <img src="https://img.shields.io/badge/Godot-4.7.2-478cbf" alt="Godot 4.7.2">
  <a href="docs/notes/compatibility.md#current-version-matrix"><img src="https://img.shields.io/badge/versions-compatibility%20matrix-blue" alt="version matrix"></a>
  <img src="https://img.shields.io/badge/license-MIT-green" alt="MIT">
</p>

English · [简体中文](README.zh.md)

Mornlea is an independent voxel survival game. It has its own client, authoritative server, world format, and binary protocol. It does not speak the Minecraft protocol, and it does not load Minecraft saves or Mojang assets.

Local play and TCP play use the same login and simulation path. The server decides world and player outcomes. The client keeps mirrors, prediction, and presentation.

Current contract versions (protocol, save schemas, engine ABI, benchmark scenario) are listed in one place: the [version matrix](docs/notes/compatibility.md#current-version-matrix).

## Features

**World.** Procedural terrain, oak trees and saplings, short grass, ores, flowing water, and snow cover. The server advances a fixed day length, seasons, temperature, and weather (clear, rain, thunder). Sky light and block light are derived on the client from the authoritative block mirror. Worlds, players, hostile mobs, and passive mobs persist.

**Survival.** Break and place blocks, tools with durability, personal 2×2 crafting and a 3×3 workbench, furnaces, and chests. Farm wheat, potatoes, and carrots. Hunger, food, oxygen, health, fall damage, and iron armor are server-authoritative. Combat includes swords, bows, and two hostile kinds (nightwalkers and bone throwers), plus passive cattle. Hold Shift to sneak and double-tap `W` to sprint. A new player starts with an empty inventory. World difficulty is `peaceful`, `normal`, or `hard`.

**Multiplayer.** `mornlea-server` (`packages/engine/crates/server`) is the Rust authoritative headless TCP server: no authentication or encryption, at most 8 players, and no in-game server browser. Currently it binds loopback addresses for local runs.

**Companions.** The Rust server can run up to four named companions and their `go_to`, `follow`, `mine`, and `place` tasks. An optional Python service (`packages/agent`) plans and speaks; it cannot write the world by itself.

**Client.** The desktop client is the Godot + pure Rust (`godot-rust`) application in `apps/mornlea-godot`, driven by `packages/engine/crates/godot` and `packages/engine/crates/client`. In the current phase it targets CPU-only software rendering.

## Screenshots

Headless visual baselines, 640×360. They are the tracked world scenes, not a live recording.

| Noon terrain | Oak grove |
| --- | --- |
| ![Noon terrain](testdata/visual-golden/world/terrain-noon.png) | ![Oak grove](testdata/visual-golden/world/oak-grove.png) |
| Rain | Snow cover |
| ![Rain at noon](testdata/visual-golden/world/rain-noon.png) | ![Snow cover](testdata/visual-golden/world/snow-cover.png) |

## Requirements

- Rust 1.97.1 from rustup. The pin is `packages/engine/rust-toolchain.toml`.
- A C/C++ toolchain. On macOS that is Xcode Command Line Tools:

```bash
xcode-select --install
```

- Make.
- Python 3.12 and `uv` for repository audits (`packages/audit`) and the optional companion agent (`packages/agent`).
- Godot 4.7.2 Standard for the desktop client. See [apps/mornlea-godot/README.md](apps/mornlea-godot/README.md).

## Quick start

```bash
git clone https://github.com/chenyang-zz/mornlea.git
cd mornlea
make rust
make godot-build
```

`make rust` builds and stages the pinned Rust `engine` library. `make godot-build` builds and verifies the debug and release Godot GDExtension.

## Usage

Start the Rust authoritative server on loopback in one terminal:

```bash
rustup run 1.97.1 cargo run --locked --manifest-path packages/engine/Cargo.toml -p server --bin mornlea-server -- --serve --world worlds/rust-local --listen 127.0.0.1:25565
```

Then connect with the Godot desktop client. On macOS (software renderer):

```bash
scripts/godot/macos-cpu.sh -- --mornlea-rust-server=127.0.0.1:25565
```

On Linux with Mesa `llvmpipe`, or to export a Linux x86_64 bundle with `make godot-export-linux`, see [apps/mornlea-godot/README.md](apps/mornlea-godot/README.md). More server flags are in [docs/notes/lan-server.md](docs/notes/lan-server.md).

### Controls

| Input | Action |
| --- | --- |
| `W` `A` `S` `D` | Move |
| Space | Jump; hold to swim up |
| Double-tap `W` | Sprint while moving forward |
| Left Shift | Sneak |
| Mouse | Look |
| Hold left button | Mine, melee, or draw a bow |
| Hold right button | Use: place, open, till, eat, doors, beds, workbench, equip armor |
| `1`–`9` | Hotbar slot |
| `E` | Inventory, or close the open container |
| `Q` | Drop one item from the selected hotbar slot |
| Enter | Chat, including `@name command` for a companion |
| `F5` | Cycle the camera |
| Esc | Close the open panel, or pause |
| `F3` | Debug panel, only with `--dev` |

Inventory clicks can move a whole stack, split a stack, or quick-move it. The server applies the move. Numbers, recipes, and companion commands are in [docs/notes/gameplay.md](docs/notes/gameplay.md).

## Project structure

The legacy Go workspace and transitional `client_legacy` crate have been retired. Active code lives in Rust, Godot, and Python packages:

```text
packages/
  engine/      Rust workspace: domain, engine, world, protocol, storage, client, server, godot
  contracts/   JSON contracts shared by Rust and Python (companion-agent)
  agent/       optional Python companion agent
  audit/       architecture and repository governance audits
apps/
  mornlea-godot/   Godot + pure Rust (godot-rust) desktop client
assets/
  packs/pastelcraft/   default Pastelcraft texture subset and notices
```

Rust owns the authoritative server, protocol, storage, client core, Godot `godot-rust` presentation extension, and numerical kernel `engine` (mesh, light, collision, raycast, physics, worldgen, fluids, pathfinding). The running architecture is described in [docs/architecture.md](docs/architecture.md), and the target end state is described in [docs/architecture-target.md](docs/architecture-target.md).

## Documentation

| Topic | Document |
| --- | --- |
| Gameplay | [docs/notes/gameplay.md](docs/notes/gameplay.md) |
| Configuration | [docs/notes/configuration.md](docs/notes/configuration.md) |
| LAN server | [docs/notes/lan-server.md](docs/notes/lan-server.md) |
| Texture packs | [docs/texture-packs.md](docs/texture-packs.md) |
| Limits | [docs/notes/limitations.md](docs/notes/limitations.md) |
| Saves and protocol upgrades | [docs/notes/compatibility.md](docs/notes/compatibility.md) |
| Visual baselines | [docs/notes/visual-verification.md](docs/notes/visual-verification.md) |
| Current architecture | [docs/architecture.md](docs/architecture.md) |
| Target architecture | [docs/architecture-target.md](docs/architecture-target.md) |
| What has shipped | [docs/notes/progress.md](docs/notes/progress.md) |
| Doc index | [docs/README.md](docs/README.md) |

Several player notes are written in Chinese.

## Common commands

| Command | What it does |
| --- | --- |
| `make help` | List Makefile targets |
| `make install-hooks` | Enable [local pre-commit checks](docs/continuous-integration.md) once per clone |
| `make check-changed` | Run tests for the changes in your working tree |
| `make rust` | Build and stage the pinned Rust `engine` library |
| `make install-rust-cache` | Enable the optional [Rust cache across worktrees](docs/notes/test-quickstart.md#rust-worktree-cache) once per user |
| `make rust-cache-stats` | Show cache hits and disk usage |
| `make godot-build` | Build and verify the debug and release Godot GDExtension |
| `make godot-check` | Load the Godot project headlessly |
| `make godot-export-linux` | Export and verify the Linux x86_64 desktop bundle |
| `make companion-agent-check` | Python format, lint, types, and unit tests |
| `make companion-agent-integration` | Rust/Python process contract, no external network |

[Project standards](AGENTS.md)

## License

The project is [MIT](LICENSE).

The embedded default block textures are a renamed subset of [Pastelcraft](https://modrinth.com/resourcepack/pastelcraft) by XradicalD (Square Dreams), also MIT. Attribution is in [assets/packs/pastelcraft/ATTRIBUTION.md](assets/packs/pastelcraft/ATTRIBUTION.md). Unmapped layers fall back to procedural textures.
