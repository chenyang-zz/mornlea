# Status and limitations

This page summarizes what ships in Mornlea today, current runtime limits, and active open items.

## Shipped capabilities

- **Authoritative Rust server (`crates/server`).** Runs headless over loopback TCP and in-process Memory transport with shared login, validation, and simulation. Includes a typed `BlockId` and property block state system backed by compact `u16` section IDs (log axis, furnace facing/lit emission, chest facing/type pairing, leaf distance/persistence/decay, and door hinge/dual-half synchronization), procedural Overworld terrain with interconnected 3D caves, canyons, underground water aquifers, flowing cave-wall water springs, glowing deep lava pools, a `y <= 0` deepslate layer, and 3D ore vein clusters across all seven Overworld ore tiers (coal, iron, copper, gold, redstone, lapis, diamond) in stone and deepslate variants, enclosed Depths caverns, per-dimension rules for logical height, sky light, precipitation, and bed use, oak trees, short grass, flowing water, snow, day-night cycle, seasons, weather, temperature hypothermia, crafting, smelting, chests, door toggling, bed sleeping with occupancy checks, farming, combat, nightwalkers, bone throwers, cattle, chickens, up to four companions, slash commands, and host tick overload metrics.
- **Rust persistence (`crates/storage`).** Unversioned binary codecs with CRC-32C checksums, zstd chunk compression with xxhash-64 content checks, dual region index banks, exclusive `world.lock` leases, and atomic backup and restore tools (`tools/server/rust-server-opt-in.sh`).
- **Pure Rust client core (`crates/client`).** Maintains confirmed mirrors, pending input journal, reversible prediction, correction replay, mesh and far-LOD scheduling, crosshair and third-person camera ray queries, and ten immutable semantic presentation families.
- **Godot desktop client (`godot/` and `crates/godot`).** Uses Godot 4.8 and pure Rust (`godot-rust` 0.5.6, `api-4-8`) with CPU software rendering support, eleven active production features (`session`, `actors`, `chat`, `containers`, `menus`, `platform.desktop.lifecycle`, `platform.desktop.audio`, `platform.desktop.input`, `player_view`, `ui`, and `world`), an offline/disconnect reconnect overlay, full survival desktop controls and F5 third-person camera, live authoritative HUD attack cooldown and frozen hearts, persisted HUD scale and attack indicator settings, live texture pack switching, `--dev`-gated F3 debug overlay, 3D actor pools and billboard name tags, dynamic day-night weather, dimension-aware sky, terrain sky-light floor, and enclosed fog, CPU particles, far-LOD terrain, procedural PCM audio cues, standalone HUD presentation fixtures, and headless Linux x86_64 release export.
- **Optional companion agent (`agent/`).** Separate Python 3.12 FastAPI and LangGraph service communicating over loopback HTTP v1 and MCP v1 (`contracts/companion-agent/`) with single-worker SQLite CAS memory.
- **Repository guardrails (`tools/` and `.githooks/`).** Zero-dependency Python checkers for crate layers, comment language and task IDs, local Markdown links, source length and module layout, and targeted test preview, plus formatting-only pre-commit hooks.

## Known limitations

- **Platforms and rendering.** The Godot client supports macOS, Windows, and Linux desktop only and currently targets the [CPU-only runtime](../godot/README.md#cpu-only-runtime) using software rendering. Mobile, Web, console, GPU adaptation, and hardware GPU benchmarks are outside this phase.
- **Networking.** `mornlea-server` accepts loopback listen addresses only, supports at most 8 players, and provides no authentication, encryption, or server browser.
- **Audio provenance.** Procedural desktop audio plays all seven client-defined audio cues plus underwater bubble pops; a dedicated server-to-client spatial sound packet is not yet part of the wire protocol.
- **Development compatibility.** Wire protocol, save records, and the engine C ABI are unversioned during development and require matched builds. Existing chunks keep their stored content when a world seed changes.
- **Companions.** The optional companion service runs independently on the server host, supports at most 4 companions per world, and cannot write directly to the world.
- **Visual checks.** Automated framebuffer checks cover targeted HUD layouts and reticle inversion. World motion behavior requires human inspection.
- **Bed use in the Depths.** Beds refuse sleep and set no spawn point in the Depths. The rule table declares destruction on use, but explosion damage, nearby-monster checks, thunder daytime sleep, weather clearing, and `playersSleepingPercentage` remain open under Issue #104.
- **Dimension travel scaling.** `/dimension` and `/tp` keep horizontal coordinates. `DimensionFacts` declares the Depths 8x coordinate scale for future portal travel; no portal applies it yet.

## Open items

- **Horizon gameplay and feature parity roadmap ([Issue #104](https://github.com/chenyang-zz/mornlea/issues/104)).** Tracks the full source-verified feature and gameplay gap audit against [Horizon](https://github.com/horizon-rust/horizon) (prefer the local sibling clone at `../horizon` during development), including the completed quick-fix checklist, 12 gameplay and infrastructure gap domains, phase-deferred ecosystem boundaries, and the M0 to M4 delivery roadmap.
- **Non-Overworld companion spawn policy.** `crates/server/src/runtime/companion.rs` currently refuses to start configured companions outside the Overworld and returns `CompanionStartError::NonOverworldSpawn`.
- **Server-driven spatial sound events.** Add an authoritative server sound-event packet when footsteps, doors, and world sounds need multi-peer broadcast beyond client cues.
- **Non-loopback multiplayer security.** Defer public or LAN bind support until authentication and transport security are designed.
