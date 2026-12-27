# Mornlea

<p align="center">
  <img src="https://img.shields.io/badge/Rust-1.97.1-f74c00" alt="Rust 1.97.1">
  <img src="https://img.shields.io/badge/Godot-4.8-478cbf" alt="Godot 4.8">
  <a href="docs/compatibility.md"><img src="https://img.shields.io/badge/contracts-compatibility-blue" alt="compatibility contracts"></a>
  <img src="https://img.shields.io/badge/license-MIT-green" alt="MIT">
</p>

Mornlea is an independent voxel survival game with its own client, authoritative server, save format, and binary protocol. It does not speak the Minecraft protocol, and it does not load Minecraft saves or Mojang assets.

Local play and TCP play share the same login, validation, and simulation path. `crates/server` owns world and player outcomes. `crates/client` keeps confirmed mirrors, prediction, and presentation frames.

Current wire, save, C ABI, and asset contracts live in [docs/compatibility.md](docs/compatibility.md).

## Features

**World.** Two dimensions: procedural Overworld terrain (oak trees and saplings, short grass, coal and iron ore, flowing water, and snow cover) and the Depths (an enclosed, unlit stone cavern dimension with coal and iron ore between bedrock floor and roof layers). The server advances a fixed day-night cycle, seasons, temperature, and weather (`clear`, `rain`, and `thunder`). The client derives sky light and block light from the authoritative block mirror. Worlds, players, companions, hostile mobs, and passive mobs persist to disk.

**Survival.** Break and place blocks, use pickaxes, hoes, shovels, and shears with durability, craft in a 2x2 personal grid or a 3x3 workbench, smelt in furnaces, store items in chests, toggle doors, and sleep in beds at night to set a respawn point. Farm wheat, potatoes, and carrots with bone meal. Hunger, food, oxygen, health, fall damage, freezing hypothermia (mitigated by heat sources and intact iron armor), and iron armor with toughness are server-authoritative. Combat includes server-authoritative melee attack cooldowns, swords, craftable bows and arrows, nightwalkers, bone throwers, and passive cattle and chickens. Hold Left Shift to sneak and double-tap `W` to sprint. New players start with an empty inventory. World difficulty is `peaceful`, `easy`, `normal`, or `hard`.

**Multiplayer.** `mornlea-server` (`crates/server`) is the authoritative headless TCP server. It supports up to 8 players and chat slash commands (`/help`, `/time`, `/weather`, `/difficulty`, `/dimension`, `/give`, and `/tp`, with operator checks). Current builds accept loopback addresses only and provide no authentication, encryption, or in-game server browser.

**Companions.** The server runs up to four named companions with `go_to`, `follow`, `mine`, and `place` tasks. An optional Python service in `agent/` generates candidate plans, dialogue proposals, and memory summaries over loopback HTTP v1 and MCP v1. It cannot write to the world directly.

**Client.** The desktop client is a Godot 4.8 and pure Rust (`godot-rust`) application in `godot/`, driven by `crates/godot` and `crates/client`. It includes an offline/disconnect connect overlay, live layered texture-pack switching without restarting, persisted HUD scale and attack indicator settings, far-LOD terrain, dynamic day-night weather and CPU particles, 3D actor pools with billboard name tags, first- and third-person camera views, procedural PCM audio cues, and a `--dev`-gated `F3` debug overlay. The current phase targets CPU-only software rendering.

## Screenshots

Headless visual baselines at 640x360. These images are tracked world renders, not live recordings.

| Noon terrain | Oak grove |
| --- | --- |
| ![Noon terrain](docs/media/terrain-noon.png) | ![Oak grove](docs/media/oak-grove.png) |
| Rain | Snow cover |
| ![Rain at noon](docs/media/rain-noon.png) | ![Snow cover](docs/media/snow-cover.png) |

## Requirements

- Rust 1.97.1 installed through rustup, pinned in [rust-toolchain.toml](rust-toolchain.toml).
- A C and C++ toolchain. On macOS, install Xcode Command Line Tools:

```bash
xcode-select --install
```

- Make and Python 3 for repository checks and tooling in `tools/`.
- Python 3.12 and `uv` for the optional companion agent in `agent/`.
- Godot 4.8 Standard for the desktop client. See [godot/README.md](godot/README.md).

## Quick start

Clone the repository and build the workspace and Godot GDExtension:

```bash
git clone https://github.com/chenyang-zz/mornlea.git
cd mornlea
cargo build --locked --release
make godot-build
```

`cargo build --locked --release` builds the root Rust workspace into `target/`. `make godot-build` builds and verifies the debug and release Godot GDExtension libraries.

## Usage

Start the authoritative Rust server on loopback in one terminal:

```bash
rustup run 1.97.1 cargo run --locked -p server --bin mornlea-server -- --serve --world worlds/rust-local --listen 127.0.0.1:25565
```

Connect with the Godot desktop client. On macOS using software rendering:

```bash
tools/godot/macos-cpu.sh -- --mornlea-rust-server=127.0.0.1:25565
```

Omit `--mornlea-rust-server` to launch into the offline connect overlay, where you can enter a server address or open **Texture Packs**. For Linux with Mesa `llvmpipe` or Linux x86_64 release exports (`make godot-export-linux`), see [godot/README.md](godot/README.md). For server flags and backup operations, see [docs/server.md](docs/server.md).

### Controls

| Input | Action |
| --- | --- |
| `W`, `A`, `S`, `D` | Move |
| Double-tap `W` | Sprint while moving forward |
| Hold Left Shift | Sneak |
| Space | Jump, or hold to swim up |
| Move mouse | Look |
| Hold left mouse button | Mine, attack in melee, or draw a bow (release to shoot) |
| Right mouse button | Use target or held item (place, open, till, toggle doors, sleep in beds, equip armor), or hold to eat |
| `1` to `9` | Select hotbar slot |
| `E` | Open inventory or close the active crafting or container panel |
| `Q` | Drop one item from the selected hotbar slot or hovered container slot (`Ctrl+Q` drops a full stack) |
| `Enter` or `T` | Open chat or send a message (including `@name command` and `/command`) |
| Tab | Release or recapture the mouse during play |
| `F1` | Toggle HUD visibility |
| `F5` | Cycle first person, third person behind, and third person front |
| Esc | Close the active panel, cancel chat, or toggle the pause menu |
| `F3` | Toggle debug panel when running with `--dev` |

In inventory and container panels, left-click moves a full stack, right-click splits or places one item, shift-click quick-moves, double-click collects matching stacks, dragging distributes stacks across slots, and `1` to `9` swaps with a hotbar slot under server validation. Recipes, slash commands, and companion commands are documented in [docs/gameplay.md](docs/gameplay.md).

## Project layout

```text
Cargo.toml          Root Rust workspace and unified target/ build directory
crates/             domain, engine, world, protocol, storage, client, server, godot
godot/              Godot 4.8 + pure Rust (godot-rust) desktop client
agent/              Optional Python companion agent service
contracts/          Shared HTTP v1 and MCP v1 companion-agent contracts
assets/             Pastelcraft default textures and Mornlea model sources
testdata/           Active runtime test corpus (runtime-migration)
tests/              Workspace integration tests (runtime_corpus.rs)
tools/              Layer, comment, doc, and source checkers, CI, Godot, server, and cache tools
docs/               Architecture, layer rules, compatibility, and guides
```

Rust owns authoritative simulation, wire protocol, storage codecs, client mirrors and prediction, Godot presentation orchestration (`crates/godot`), and the windowless numerical kernel (`crates/engine`). See [docs/architecture.md](docs/architecture.md) and [docs/layers.md](docs/layers.md).

## Documentation

| Topic | Document |
| --- | --- |
| Documentation index | [docs/README.md](docs/README.md) |
| Architecture | [docs/architecture.md](docs/architecture.md) |
| Crate layers | [docs/layers.md](docs/layers.md) |
| Compatibility contracts | [docs/compatibility.md](docs/compatibility.md) |
| Gameplay | [docs/gameplay.md](docs/gameplay.md) |
| Configuration | [docs/configuration.md](docs/configuration.md) |
| Server operations | [docs/server.md](docs/server.md) |
| Texture packs | [docs/texture-packs.md](docs/texture-packs.md) |
| Testing and checks | [docs/testing.md](docs/testing.md) |
| Status and limits | [docs/status.md](docs/status.md) |
| Godot desktop client | [godot/README.md](godot/README.md) |

## Common commands

| Command | What it does |
| --- | --- |
| `make help` | List Makefile targets |
| `make install-hooks` | Enable [local pre-commit checks](docs/testing.md#pre-commit-hooks) once per clone |
| `make preflight` | Run local tool, layer, comment, doc, and source checks |
| `python3 tools/check_changed.py --dry-run` | Preview targeted checks for working tree changes |
| `python3 tools/check_layers.py` | Verify workspace crate dependencies against `tools/layers.json` |
| `make install-rust-cache` | Enable the optional [Rust worktree cache](docs/testing.md#rust-worktree-cache) once per user |
| `make rust-cache-stats` | Show Rust cache hits and disk usage |
| `make godot-build` | Build and verify the debug and release Godot GDExtension |
| `make godot-check` | Load the Godot project headlessly |
| `make godot-asset-check` | Verify generated Godot assets match their inputs |
| `make godot-export-linux` | Export and verify the Linux x86_64 desktop bundle |
| `make companion-agent-check` | Run companion agent format, lint, type, and unit checks |
| `make companion-agent-integration` | Run offline Rust and Python companion process contract tests |

Contributor rules live in [AGENTS.md](AGENTS.md).

## License

Mornlea is licensed under [MIT](LICENSE).

[Pastelcraft](https://modrinth.com/resourcepack/pastelcraft) by XradicalD (Square Dreams, MIT) is Mornlea's default texture set for block textures and tool icons (with broken tool atlas layers derived deterministically from the intact icons). Attribution and provenance records live in [assets/packs/pastelcraft/ATTRIBUTION.md](assets/packs/pastelcraft/ATTRIBUTION.md). Unmapped slots fall back to procedural textures.
