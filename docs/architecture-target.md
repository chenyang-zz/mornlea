---
doc_id: architecture-target
doc_revision: 2026-12-26.1
language: en
counterpart: architecture-target.zh.md
status: target-not-current
---
# Mornlea target architecture

This document guides new architecture decisions for the runtime after migration. See [`architecture.md`](architecture.md) for the current implementation. Approved transition exceptions leave the target unchanged.

## 1. Target decision

The final real-time product runtime has one Rust domain and runtime core, a Godot presentation host driven by pure Rust (`godot-rust`), and an independent Python service for companion AI. Rust owns authoritative state, protocol, persistence contracts, client session state, prediction, numerical kernels, and Godot presentation orchestration (`packages/engine/crates/godot`). Godot owns desktop windowing, scene trees, rendering resources, and audio/input devices. Presentation nodes do not own the authoritative game loop merely because they are written in Rust.

The final product does not use production GDScript or embedded Python as its feature language. A pure-GDScript bootstrap (`app/bootstrap/bootstrap.gd`, `app/bootstrap/setup_required.gd`) may remain only to open an unprepared project and report missing native bridge artifacts. It is a diagnostic seam and must not receive gameplay features.

## 2. Target topology

```text
                       presentation and devices
  +---------------------------------------------------------------+
  | Godot + Rust (`godot-rust` GDExtension)                      |
  | scenes / UI / input / audio / animation / resource lifecycle |
  +-----------------------------+---------------------------------+
                                | typed semantic bridge
                                v
  +---------------------------------------------------------------+
  | Rust client-core                                             |
  | protocol session / mirror / prediction / reconciliation      |
  | client state / mesh preparation / presentation snapshots     |
  +-----------------------------+---------------------------------+
                                | versioned protocol
                                v
  +---------------------------------------------------------------+
  | Rust authoritative server                                    |
  | tick / world / entities / rules / validation / persistence   |
  +-----------------------------+---------------------------------+
                                | shared deterministic crates
                                v
  +---------------------------------------------------------------+
  | Rust domain and numerical kernel                             |
  | physics / collision / worldgen / fluids / pathfinding        |
  | voxel transforms / lighting / meshing                        |
  +---------------------------------------------------------------+

  Independent Python Agent
  Planner / Dialogue / Memory / tools
             -- candidate intent over a versioned service contract -->
             Rust server -- revalidate at a tick boundary --> world state

  Go during migration only
  legacy runtime / replay oracle / differential tests / conversion tools
  (never a second online authority)
  ```

The Rust client-core and Rust server share domain and protocol crates, but never share mutable authoritative state. The Godot host sees semantic snapshots and semantic input; it does not see packet bytes, storage records, or raw numerical buffers.

## 3. Ownership by language and boundary

| Area | Final owner | Boundary rule |
|---|---|---|
| Authoritative tick and gameplay outcomes | Rust server/domain | The server is the only writer of world, player, entity, inventory, and companion outcomes. |
| Deterministic numerical work | Rust kernel | Physics, collision, raycast, worldgen, fluids, pathfinding, mesh, and light have one production implementation. |
| Network protocol and compatibility | Rust protocol | Packet schemas, codecs, framing, version negotiation, and replay identities are owned together. |
| Persistence | Rust storage/server | Storage validates current records. Only the server commits saves. |
| Client session and state | Rust client-core | Login, packet receipt, mirror updates, prediction, reconciliation, budgets, and semantic frame assembly live here. |
| Scene and presentation features | Godot plus Rust (`godot-rust`) | Native `#[derive(GodotClass)]` feature nodes map typed semantic values to scenes, controls, audio cues, animation, and resources within explicit budgets. |
| Godot native adapter | Rust GDExtension (`packages/engine/crates/godot`) | One crate owns lifecycle, typed bridge conversion, buffer validation, feature host orchestration, and the client-core link. |
| Companion AI | Independent Python service | It returns bounded candidates and summaries; the Rust server validates every world effect. |
| Migration and offline tooling | Go temporarily, then Rust/tooling | Go may compare old and new runtimes offline, but it is not a final real-time product dependency. |

Python in the runtime architecture belongs exclusively to the independent companion Agent service (`packages/agent`), with its own process, lockfile, contracts, and failure policy. Embedded Python inside `apps/mornlea-godot/` is forbidden.

## 4. What Rust presentation in Godot does and does not mean

Implementing Godot host and feature orchestration in Rust (`godot-rust`) is a single-language presentation decision, not a permission to blur presentation with authoritative simulation. Presentation feature nodes under `packages/engine/crates/godot/src/host/` and `packages/engine/crates/godot/src/features/` may own feature assembly, scene lifecycle, UI state mapping, input adaptation, audio routing, animation triggers, and other bounded presentation orchestration. They may not bypass `client`, own authoritative rules, implement protocol codecs, handle saves, run physics integration, execute per-cell numerical loops, or write to the server directly.

If a future feature needs designer-authored behavior, its data and execution model must remain deterministic and server-validatable. A Godot scene callback cannot become an implicit authority. A separate sandboxed scripting or data-driven change would be required for extensible gameplay behavior.

Embedded Python runtimes (including Py4Godot and bundled CPython) are retired and structurally forbidden under `apps/mornlea-godot/`. The Godot project must not introduce embedded Python, system Python, runtime installation, or production GDScript gameplay features outside the diagnostic bootstrap allowlist.

## 5. Runtime data flow

```text
Godot input
  -> Rust presentation semantic InputBatch
  -> Rust client-core
  -> Rust protocol/session
  -> Rust authoritative server tick
  -> validated world mutation and persistence observation
  -> Rust protocol snapshot
  -> Rust client-core mirror/reconciliation/presentation snapshot
  -> Rust presentation feature nodes (godot-rust)
  -> Godot scene, UI, audio, and rendering resources
```

The server is the sole authority. Client prediction is reversible and is replaced or corrected by confirmed snapshots. AI proposals enter the same validated command path as human input. Local Memory and remote TCP are transport choices over the same login, packet, validation, and server-core path; local mode must not become a privileged simulation implementation.

Cross-boundary calls are coarse-grained and bounded. A frame, input batch, world publication, or entity set crosses a boundary as an owned semantic value or immutable snapshot. Per-cell FFI, raw pointer retention, and repeated byte shuffling across host boundaries are prohibited.

## 6. Target Rust crate direction

Arrows point to permitted production dependencies inside the workspace. `packages/engine/tests/layers.rs` checks Cargo metadata across aliases, build scripts, optional dependencies and platforms.

```text
domain
engine
world        -> domain, engine
protocol     -> domain
storage      -> domain
client       -> domain, engine, world, protocol
server       -> domain, engine, world, protocol, storage
godot        -> client, domain, protocol
```

Cargo names match the directories under `packages/engine/crates/`. Select the local Godot extension with `-p godot@0.1.0` because the upstream `godot` package is also in the lockfile. Its dependency key is `godot_api`. Deployment keeps the external `libmornlea_engine` and `libmornlea_godot` library names. Recorded migration cases still identify their original producers.

The domain owns items, mining rules and chunk sections. Save validation borrows packed data. Network snapshots can transfer ownership. The protocol derives packet types and both dispatch directions from one registry. Storage has no dependency on protocol. The server owns world writes and commits saves under the [compatibility contract](notes/compatibility.md).

The multiplayer mining HUD uses confirmed progress. Client core predicts cracks and block removal from pending inputs. The near mesh temporarily hides the target. When the server rejects an input, the client replays the remaining inputs from confirmed state. Prediction cannot change chunk revisions, drops or inventory. The `godot` crate updates the native bridge and presentation nodes together, and Godot renders `mining_feedback`. The independent Python Agent can still only propose actions.

### Where state lives

| Boundary | Owns | Receives or returns |
|---|---|---|
| `domain` | Valid identities, commands, events, item and section values | Immutable values. No host, wire, disk or engine dependencies. |
| `engine` | Numerical integration, collision queries, meshing and generation | Caller-owned grids and buffers. Knows no sessions or save files. |
| `world` | World materials, dimension seeds and block collision shapes shared by authority and prediction | Converts domain facts to kernel inputs without owning a chunk, clock, player or connection. |
| `protocol` and `storage` | Wire framing and disk records respectively | Each codec admits a complete value before publishing it. Neither calls the other. |
| `server` | Residents, tick transactions, outbound queues and durable acknowledgments | A tick stages changes. Publication retains the exact recipient and admitted record prefix. A worker returns a result only to the request that issued it. |
| `client` | Confirmed mirror, pending controls, replay, mesh work and frame publication | The session accepts authoritative observations. A rejected prediction cannot overwrite the mirror or publish a stale mesh. |
| `godot` (`godot-rust`) | Native resource lifetimes, feature activation, scenes and interaction | The extension validates typed frames and drives presentation nodes directly. It never writes gameplay state. |
| Independent Agent | Request lifetime, fenced memory and candidate generation | HTTP and MCP carry proposals and read-only observations. Only the server accepts an action. |

### Migration order and checks

1. Enforce the dependency graph with Cargo metadata. Shared numerical rules must work without a network connection, renderer or writable store.
2. Move shared world construction and collision lookup behind `world`. Move all consumers together. Verify both dimensions and every registered block against the existing runtime data.
3. Separate session, chunk, companion, publication and tick responsibilities inside the server. Keep one writer. Re-run rejection, cancellation, rollback and reconnect cases at the owning boundaries.
4. Verify each host and tool through its own entry points. After the ownership changes, simplify the local algorithms and retest their callers.

The architectural reference is [Horizon at 5c0aadc](https://github.com/horizon-rust/horizon/tree/5c0aadc25eb9ee84298178141739fe4a4227a1d6). Its `Cargo.toml`, `tools/layers.json`, `crates/horizon-world/src/world_movement.rs`, `crates/horizon-world/src/level/mod.rs` and `crates/horizon-world/tests/it/world_movement.rs` separate shared world behavior from host code. Putting these adaptations in the domain would make codecs depend on the numerical engine. Putting them in each host would duplicate world rules. The separate world crate keeps both dependencies local to their callers.

## 7. Test ownership

| Test concern | Final home | Required evidence |
|---|---|---|
| Rules, tick ordering, authority, persistence | Rust server/domain/storage | Unit, property, fuzz, failure-injection, and deterministic replay tests |
| Physics, worldgen, fluid, mesh, light | Rust kernel | Numerical oracles, property tests, benchmark records, and cross-platform determinism checks |
| Protocol and persistence | Rust protocol/storage | Wire fixtures and replay, save round trips, malformed inputs, checksums and failure recovery |
| Client mirror, prediction, reconciliation | Rust client-core | Transcript parity, correction/replay tests, bounded-queue and race tests |
| Godot presentation | Rust (`godot` crate) and Godot headless/CPU test harness | Typed-bridge contract tests, scene lifecycle tests, input/UI/audio behavior, and semantic visual evidence |
| AI service | Standalone Python service | HTTP/MCP contract tests, candidate validation tests, cancellation and persistence-isolation tests |
| Migration parity | Go temporarily | Offline differential replay against the Rust reference; no Go-only behavior is accepted as a final contract |

Tests follow the final owner. A Go test that exists only because the current implementation is Go is migration evidence, not a reason to keep gameplay ownership in Go.

## 8. Migration sequence

Migration proceeds through Rust foundation stages F1–F3, then the reversible presentation, tooling and release stages P8–P14. The Rust server is the sole world writer. Recovery uses a current-format backup. Use offline replay for diagnosis.

## 9. Explicit no-go directions

- Do not add new authoritative gameplay logic to Go because the current server is still Go.
- Do not reintroduce embedded Python (`py4godot`/CPython) or production GDScript gameplay features into `apps/mornlea-godot/`.
- Do not make Godot Physics or scene state authoritative.
- Do not let Godot presentation nodes bypass `client` to call raw protocol, engine, or storage ABIs directly.
- Do not maintain Go and Rust as concurrent online authorities or use a shadow writer.
- Do not move data one cell at a time across FFI boundaries.
- Do not make the standalone Agent service a library embedded in the game client.
- Do not interpret a successful Godot pilot as permission to skip the Rust server/client-core convergence stages.

Only an approved, time-bounded transition exception changes this target.

## 10. Rust foundation stages, later features, and No-Go rollback

P7 decided Go for the remote-TCP pilot only. That decision does not authorize a default-client switch or new Go real-time ownership. Later work is blocked on independently proposed Rust foundation stages:

| Stage | Owner | Prerequisite | Exit condition | Rollback |
|---|---|---|---|---|
| [F1](../openspec/changes/archive/2026-09-21-rust-runtime-foundation/proposal.md) | Rust domain, protocol, storage contracts, and numerical kernels | P7 Go | Rust contract tests and numerical replay | Allow offline replay only |
| [F2](../openspec/changes/rust-authoritative-server/proposal.md) | Rust authoritative server | [F1](../openspec/changes/archive/2026-09-21-rust-runtime-foundation/proposal.md) | Deterministic replay, save round trips, failure recovery, shared Memory/TCP semantics | Stop the writer and restore a current-format backup |
| [F3](../openspec/changes/rust-client-core/proposal.md) | Rust client-core and typed Godot bridge | F1; F2 protocol | Transcript parity, correction/replay, bounded bridge, repeated lifecycle | Keep the pilot Go core without adding features |
| [P8](../openspec/changes/godot-production-terrain/proposal.md) | Production terrain presentation | [F3](../openspec/changes/rust-client-core/proposal.md) | Independent world feature against Rust semantic families | Disable the catalog entry; keep the old client default |
| [P9](../openspec/changes/godot-complete-actors/proposal.md) | Complete entities and effects | [F3](../openspec/changes/rust-client-core/proposal.md) | Independently disableable actor features | Disable by catalog |
| [P10](../openspec/changes/godot-ui-migration/proposal.md) | UI migration | [F3](../openspec/changes/rust-client-core/proposal.md) | Godot Control plus pure Rust (`godot-rust`); no embedded Python, production GDScript, or new WebView ownership | Keep the old UI client |
| [P11](../openspec/changes/godot-desktop-audio/proposal.md) | Audio and desktop devices | [F3](../openspec/changes/rust-client-core/proposal.md) | Semantic cues; headless touches no device | Disable the adapter |
| [P12](../openspec/changes/godot-production-tooling/proposal.md) | Tooling | F1–F3 as applicable | Offline replay and presentation tests; no dual online authority | Continue the old toolchain |
| [P13](../openspec/changes/godot-desktop-packaging/proposal.md) | Local play and desktop release | F2–F3 | Local/remote share one Rust path; desktop-only closure | Return to remote-only or the old client |
| [P14](../openspec/changes/godot-default-client-switch/proposal.md) | Default switch and retirement | F1–P13 complete | Two release cycles and a usable rollback package | Restore the previous release; prohibit partial deletion |

These links identify planning changes, not completed implementations. F1 owns shared contracts, F2 owns Rust server authority, and F3 consumes the accepted F2 protocol/session surface. Completion status belongs to each linked change record.

P12 first supplies the capture/identity/coverage infrastructure needed by P8–P11, then accepts individual producer handoffs after their feature evidence exists. This ordering avoids a tooling/feature dependency cycle. A handoff changes only named semantic cases; remaining cases keep their old producer and regression checks. P13 qualifies exported desktop evidence; P14 consumes two complete release cycles and the rollback package before switching defaults or retiring transition components. The stable project root survives Bootstrap retirement; qualified native diagnostics must replace the migration Bootstrap first.

No-Go rollback for the current pilot remains additive: removing `apps/mornlea-godot/`, the Rust GDExtension (`packages/engine/crates/godot`), the Go client-core ABI, and optional `scripts/godot` entry points restores pre-pilot production behavior. Pilot failure must not rewrite saves or default configuration. After a P7 Go, later features stay independently reversible without deleting the stable project root. Rust migration uses offline replay rather than a dual online writer; it never runs two online authorities.
