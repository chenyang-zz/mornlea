# Status and limitations

This page summarizes what ships in Mornlea today, current runtime limits, and active open items.

## Shipped capabilities

- **Authoritative Rust server (`crates/server`).** Runs headless over loopback TCP and in-process Memory transport with shared login, validation, and simulation. Includes procedural Overworld terrain, oak trees, short grass, ores, flowing water, snow, day-night cycle, seasons, weather, crafting, smelting, chests, farming, combat, nightwalkers, bone throwers, cattle, and up to four companions.
- **Rust persistence (`crates/storage`).** Unversioned binary codecs with CRC-32C checksums, zstd chunk compression with xxhash-64 content checks, dual region index banks, exclusive `world.lock` leases, and atomic backup and restore tools (`tools/server/rust-server-opt-in.sh`).
- **Pure Rust client core (`crates/client`).** Maintains confirmed mirrors, pending input journal, reversible prediction, correction replay, mesh scheduling, and ten immutable semantic presentation families.
- **Godot desktop client (`godot/` and `crates/godot`).** Uses Godot 4.7.2 and pure Rust (`godot-rust` 0.5.5) with CPU software rendering support, six active production features (session, actors, desktop input, player view, UI, and world), two explicitly disabled skeletons (audio and lifecycle), standalone HUD presentation fixtures, and headless Linux x86_64 release export.
- **Optional companion agent (`agent/`).** Separate Python 3.12 FastAPI and LangGraph service communicating over loopback HTTP v1 and MCP v1 (`contracts/companion-agent/`) with single-worker SQLite CAS memory.
- **Repository guardrails (`tools/` and `.githooks/`).** Zero-dependency Python checkers for crate layers, comment language and task IDs, local Markdown links, source length and module layout, and targeted test preview, plus formatting-only pre-commit hooks.

## Known limitations

- **Platforms and rendering.** The Godot client supports macOS, Windows, and Linux desktop only and currently targets the [CPU-only runtime](../godot/README.md#cpu-only-runtime) using software rendering. Mobile, Web, console, GPU adaptation, and hardware GPU benchmarks are outside this phase.
- **Networking.** `mornlea-server` accepts loopback listen addresses only, supports at most 8 players, and provides no authentication, encryption, or server browser.
- **Desktop interaction coverage.** Some survival interactions (such as opening doors, sleeping in beds, moving water with buckets, or placing torches) are not yet wired into every Godot desktop input path.
- **Development compatibility.** Wire protocol, save records, and the engine C ABI are unversioned during development and require matched builds. Existing chunks keep their stored content when a world seed changes.
- **Companions.** The optional companion service runs independently on the server host, supports at most 4 companions per world, and cannot write directly to the world.
- **Visual checks.** Automated framebuffer checks cover targeted HUD layouts and reticle inversion. World motion behavior requires human inspection.

## Open items

- **Non-Overworld companion spawn policy.** `crates/server/src/runtime/companion.rs` currently refuses to start configured companions outside the Overworld and returns `CompanionStartError::NonOverworldSpawn`.
- **Remaining desktop client features.** Wire the remaining survival interactions, desktop audio cues, and lifecycle feature adapters into `godot/config/feature_catalog.tres`.
- **Host clock edge cases.** Expand clock and overload test coverage in `crates/server`.
- **Non-loopback multiplayer security.** Defer public or LAN bind support until authentication and transport security are designed.
