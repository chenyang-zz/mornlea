# Crate layers

Mornlea enforces an acyclic dependency graph across the root Rust workspace (`Cargo.toml`). The machine-readable specification lives in [../tools/layers.json](../tools/layers.json) and is checked by `python3 tools/check_layers.py`.

This structure follows [Horizon's](https://github.com/horizon-rust/horizon) layer model (`tools/layers.json` and `docs/layers.md` at `ea1a1b2798e0eb744e43032f2a606f4858eaf210`), adapted to Mornlea's eight workspace crates.

## Layer definitions

Workspace crates belong to four shipped layers, plus a reserved `tool` layer for offline tooling crates:

| Layer | Purpose | Workspace crates |
| --- | --- | --- |
| `foundation` | Pure domain types, stateless numerical kernels, and shared world rules | `domain`, `engine`, `world` |
| `codec` | Wire framing and disk record codecs | `protocol`, `storage` |
| `runtime` | Authoritative server simulation and client session core | `client`, `server` |
| `presentation` | Godot `godot-rust` bridge, feature host, and presentation nodes | `godot` |
| `tool` | Offline verification and developer utilities isolated from shipped runtimes | None in the workspace today |

## Workspace dependency matrix

Every normal, build, and platform-specific workspace dependency in `crates/*/Cargo.toml` must stay within the table below:

| Crate | Layer | Permitted workspace dependencies | Role |
| --- | --- | --- | --- |
| `domain` | `foundation` | None | Checked IDs, coordinates, item stacks, chunk sections, commands, and events |
| `engine` | `foundation` | None | Stateless meshing, lighting, collision, raycast, physics, worldgen, LOD, fluids, and pathfinding (`rlib`, `cdylib`) |
| `world` | `foundation` | `domain`, `engine` | Shared block materials, dimension seeds, fluid rules, and collision shapes |
| `protocol` | `codec` | `domain` | Unversioned binary packet registry, framing, login admission, and zstd chunk envelopes |
| `storage` | `codec` | `domain` | Unversioned world, player, mob, companion, chunk, and region-bank codecs with CRC-32C |
| `client` | `runtime` | `domain`, `engine`, `world`, `protocol` | Session state, confirmed mirrors, prediction, replay, mesh scheduling, and immutable presentation frames |
| `server` | `runtime` | `domain`, `engine`, `world`, `protocol`, `storage` | Sole authoritative tick, rules, Memory and TCP transports, async persistence, and companion HTTP and MCP adapters |
| `godot` | `presentation` | `client`, `domain`, `protocol` | GDExtension (`libmornlea_godot`), `MornleaClientBridge`, `MornleaFeatureHost`, and native presentation feature nodes |

Select the local presentation crate with `-p godot@0.1.0` because upstream `godot` 0.5.6 is present in `Cargo.lock` under the dependency alias `godot_api`. Dev-dependencies (`server` and `storage` in `crates/godot/Cargo.toml`) are limited to tests and never enter production builds.

## Why same-layer isolation matters

Layer ordering alone is not enough. Mornlea also restricts dependencies between crates in the same layer and skips layers where direct access would break ownership:

- **`domain` and `engine` stay independent.** Keeping `domain` free of numerical code ensures `protocol` and `storage` never pull in `engine`. Keeping `engine` free of `domain` keeps the numerical kernel stateless and reusable across the C ABI. `world` combines both only for callers that need shared world semantics.
- **`protocol` and `storage` never import each other.** Network packets and save files evolve independently. Separating them prevents wire framing details from leaking into disk records or forcing disk layouts onto network snapshots.
- **`client` and `server` never import each other.** `client` cannot import `server` or `storage`, so local Memory play cannot bypass login admission, packet codecs, or server authority. `server` cannot import `client` or `godot`, keeping `mornlea-server` headless and free of window or presentation code.
- **`godot` never imports `engine`, `world`, `storage`, or `server`.** Presentation nodes consume validated `PresentationFrame` values from `client` and submit typed semantic input back to `client`. They cannot run direct physics loops, decode raw save files, or mutate server state.

## Checking layer rules

Run the layer check after editing any `Cargo.toml` file:

```bash
python3 tools/check_layers.py
```

The checker inspects `cargo metadata` for the root workspace, verifies that every crate is registered in `tools/layers.json`, and enforces both `workspace_deps` and `external_deps` allowlists across normal, build, optional, and target-specific sections.
