---
doc_id: architecture-target
doc_revision: 2026-12-12.5
language: en
counterpart: architecture-target.zh.md
status: target-not-current
---
# Mornlea target architecture

This document guides new architecture decisions for the runtime after migration. See [`architecture.md`](architecture.md) for the current implementation. Approved transition exceptions leave the target unchanged.

## 1. Target decision

The final real-time product runtime has one Rust domain and runtime core, a Godot presentation host driven by embedded Python, and an independent Python service for companion AI. Rust owns authoritative state, protocol, persistence contracts, client session state, prediction, and numerical kernels. Godot/Python owns scene composition and presentation behavior. Python does not own the authoritative game loop merely because it is the Godot scripting language.

The final product does not use production GDScript as its feature language. A pure-GDScript bootstrap may remain during migration only to open an unprepared project and report missing native/Python artifacts. It is a transition mechanism and must not receive gameplay features.

## 2. Target topology

```text
                       presentation and devices
  +---------------------------------------------------------------+
  | Godot + qualified embedded Python                            |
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
| Scene and presentation features | Godot plus embedded Python | Python maps typed semantic values to scenes, controls, audio cues, animation, and resources within explicit budgets. |
| Godot native adapter | Rust GDExtension | One typed bridge owns lifecycle, conversion, buffer validation, and the client-core link. Python never loads a raw C symbol. |
| Companion AI | Independent Python service | It returns bounded candidates and summaries; the Rust server validates every world effect. |
| Migration and offline tooling | Go temporarily, then Rust/tooling | Go may compare old and new runtimes offline, but it is not a final real-time product dependency. |

The two Python environments are intentionally separate. The embedded Godot Python runtime is a product dependency with a pinned, reproducible distribution closure. The companion Agent Python environment is an independent service with its own process, lockfile, contracts, and failure policy. Neither imports the other.

## 4. What Python does and does not mean

Using Python as the Godot scripting language is a presentation decision, not a decision to put the game simulation in an interpreter. Godot Python may own feature assembly, scene lifecycle, UI state mapping, input adaptation, audio routing, animation triggers, and other bounded presentation orchestration. It may not own authoritative rules, protocol codecs, client prediction, save handling, physics integration, per-cell numerical loops, or direct server writes.

If a future feature needs designer-authored behavior, its data and execution model must remain deterministic and server-validatable. A Python callback cannot become an implicit authority. A separate sandboxed scripting or data-driven change would be required for extensible gameplay behavior; it is not created by adding Python code to a Godot feature.

The embedded Python runtime must pass editor, headless, export, isolation, lifecycle, and repeated teardown qualification. The current Py4Godot derivative is evidence for the migration path, not an unconditional final dependency. If it cannot meet those requirements, the project must qualify a successor or stop the Godot product cutover; it must not silently introduce system Python, runtime installation, or GDScript gameplay fallback.

## 5. Runtime data flow

```text
Godot input
  -> Python semantic InputBatch
  -> Rust client-core
  -> Rust protocol/session
  -> Rust authoritative server tick
  -> validated world mutation and persistence observation
  -> Rust protocol snapshot
  -> Rust client-core mirror/reconciliation/presentation snapshot
  -> Python typed feature views
  -> Godot scene, UI, audio, and rendering resources
```

The server is the sole authority. Client prediction is reversible and is replaced or corrected by confirmed snapshots. AI proposals enter the same validated command path as human input. Local Memory and remote TCP are transport choices over the same login, packet, validation, and server-core path; local mode must not become a privileged simulation implementation.

Cross-language calls are coarse-grained and bounded. A frame, input batch, world publication, or entity set crosses a boundary as an owned semantic value or immutable snapshot. Per-cell FFI, raw pointer retention, and repeated byte shuffling between Python, Go, and Rust are prohibited.

## 6. Target Rust crate direction

Arrows point to permitted production dependencies inside the workspace. `packages/engine/tests/layers.rs` checks Cargo metadata across aliases, build scripts, optional dependencies and platforms. The transitional window client `client` stays independent.

```text
domain
engine
world        -> domain, engine
protocol     -> domain
storage      -> domain
client_core  -> domain, engine, world, protocol
server       -> domain, engine, world, protocol, storage
godot        -> client_core, domain, protocol
client
```

Cargo names match the directories under `packages/engine/crates/`. Select the local Godot extension with `-p godot@0.1.0` because the upstream `godot` package is also in the lockfile. Its dependency key is `godot_api`. Deployment keeps the external `libmornlea_engine`, `libmornlea_client` and `libmornlea_godot` library names. Recorded migration cases still identify their original producers.

The domain owns items, mining rules and chunk sections. Save validation borrows packed data. Network snapshots can transfer ownership. The protocol derives packet types and both dispatch directions from one registry. Storage has no dependency on protocol. The server owns world writes and commits saves under the [compatibility contract](notes/compatibility.md).

The multiplayer mining HUD uses confirmed progress. Client core predicts cracks and block removal from pending inputs. The near mesh temporarily hides the target. When the server rejects an input, the client replays the remaining inputs from confirmed state. Prediction cannot change chunk revisions, drops or inventory. Upgrade the Rust bridge and embedded Python together. Godot renders `mining_feedback`. The independent Python Agent can still only propose actions.

### Where state lives

| Boundary | Owns | Receives or returns |
|---|---|---|
| `domain` | Valid identities, commands, events, item and section values | Immutable values. No host, wire, disk or engine dependencies. |
| `engine` | Numerical integration, collision queries, meshing and generation | Caller-owned grids and buffers. Knows no sessions or save files. |
| `world` | World materials, dimension seeds and block collision shapes shared by authority and prediction | Converts domain facts to kernel inputs without owning a chunk, clock, player or connection. |
| `protocol` and `storage` | Wire framing and disk records respectively | Each codec admits a complete value before publishing it. Neither calls the other. |
| `server` | Residents, tick transactions, outbound queues and durable acknowledgments | A tick stages changes. Publication retains the exact recipient and admitted record prefix. A worker returns a result only to the request that issued it. |
| `client_core` | Confirmed mirror, pending controls, replay, mesh work and frame publication | The session accepts authoritative observations. A rejected prediction cannot overwrite the mirror or publish a stale mesh. |
| `godot` and embedded Python | Native resource lifetimes, feature activation, scenes and interaction | The extension validates typed frames. Python controls presentation. Neither writes gameplay state. |
| Independent Agent | Request lifetime, fenced memory and candidate generation | HTTP and MCP carry proposals and read-only observations. Only the server accepts an action. |
| `client` | Transitional window, GPU targets and WebView | The existing C ABI remains isolated from the Rust session host. |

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
| Protocol and save compatibility | Rust protocol/storage | Golden wire/save fixtures, retired and future version rejection, malformed-input tests, and replay corpus |
| Client mirror, prediction, reconciliation | Rust client-core | Transcript parity, correction/replay tests, bounded-queue and race tests |
| Godot presentation | Godot/Python test harness | Typed-bridge contract tests, scene lifecycle tests, input/UI/audio behavior, and semantic visual evidence |
| AI service | Standalone Python service | HTTP/MCP contract tests, candidate validation tests, cancellation and persistence-isolation tests |
| Migration parity | Go temporarily | Offline differential replay against the Rust reference; no Go-only behavior is accepted as a final contract |

Tests follow the final owner. A Go test that exists only because the current implementation is Go is migration evidence, not a reason to keep gameplay ownership in Go.

## 8. Migration sequence

Migration proceeds through Rust foundation stages F1–F3, then the reversible presentation, tooling, and release stages P8–P14. Rollback uses the previous release or an offline replay/oracle path. Go and Rust never act as simultaneous online authorities, and migration does not silently rewrite saves.

## 9. Explicit no-go directions

- Do not add new authoritative gameplay logic to Go because the current server is still Go.
- Do not add new real-time gameplay, protocol, prediction, or persistence logic to Python because Godot supports Python.
- Do not make Godot Physics or scene state authoritative.
- Do not let Godot/Python call raw protocol, engine, client-core, or storage ABIs.
- Do not maintain Go and Rust as concurrent online authorities or use a shadow writer.
- Do not move data one cell at a time across FFI boundaries.
- Do not make the standalone Agent service a library embedded in the game client.
- Do not interpret a successful Godot pilot as permission to skip the Rust server/client-core convergence stages.

Only an approved, time-bounded transition exception changes this target.

## 10. Rust foundation stages, later features, and No-Go rollback

P7 decided Go for the remote-TCP pilot only. That decision does not authorize a default-client switch or new Go real-time ownership. Later work is blocked on independently proposed Rust foundation stages:

| Stage | Owner | Prerequisite | Exit condition | Rollback |
|---|---|---|---|---|
| [F1](../openspec/changes/archive/2026-09-21-rust-runtime-foundation/proposal.md) | Rust domain, protocol, storage contracts, and numerical kernels | P7 Go | Replay/oracle agreement with Go; no second online writer | Keep the Go production path |
| [F2](../openspec/changes/rust-authoritative-server/proposal.md) | Rust authoritative server | [F1](../openspec/changes/archive/2026-09-21-rust-runtime-foundation/proposal.md) | Deterministic replay, current save round trips, failure-path parity, shared Memory/TCP semantics | Keep Go authority; never dual-write |
| [F3](../openspec/changes/rust-client-core/proposal.md) | Rust client-core and typed Godot bridge | F1; F2 protocol | Transcript parity, correction/replay, bounded bridge, repeated lifecycle | Keep the pilot Go core without adding features |
| [P8](../openspec/changes/godot-production-terrain/proposal.md) | Production terrain presentation | [F3](../openspec/changes/rust-client-core/proposal.md) | Independent world feature against Rust semantic families | Disable the catalog entry; keep the old client default |
| [P9](../openspec/changes/godot-complete-actors/proposal.md) | Complete entities and effects | [F3](../openspec/changes/rust-client-core/proposal.md) | Independently disableable actor features | Disable by catalog |
| [P10](../openspec/changes/godot-ui-migration/proposal.md) | UI migration | [F3](../openspec/changes/rust-client-core/proposal.md) | Godot Control plus embedded Python; no production GDScript or new WebView ownership | Keep the old UI client |
| [P11](../openspec/changes/godot-desktop-audio/proposal.md) | Audio and desktop devices | [F3](../openspec/changes/rust-client-core/proposal.md) | Semantic cues; headless touches no device | Disable the adapter |
| [P12](../openspec/changes/godot-production-tooling/proposal.md) | Tooling | F1–F3 as applicable | Offline replay and presentation tests; no dual online authority | Continue the old toolchain |
| [P13](../openspec/changes/godot-desktop-packaging/proposal.md) | Local play and desktop release | F2–F3 | Local/remote share one Rust path; desktop-only closure | Return to remote-only or the old client |
| [P14](../openspec/changes/godot-default-client-switch/proposal.md) | Default switch and retirement | F1–P13 complete | Two release cycles and a usable rollback package | Restore the previous release; prohibit partial deletion |

These links identify planning changes, not completed implementations. F1 owns shared contracts, F2 owns Rust server authority, and F3 consumes the accepted F2 protocol/session surface. Completion status belongs to each linked change record.

P12 first supplies the capture/identity/coverage infrastructure needed by P8–P11, then accepts individual producer handoffs after their feature evidence exists. This ordering avoids a tooling/feature dependency cycle. A handoff changes only named semantic cases; remaining cases keep their old producer and regression checks. P13 qualifies exported desktop evidence; P14 consumes two complete release cycles and the rollback package before switching defaults or retiring transition components. The stable project root survives Bootstrap retirement; qualified native diagnostics must replace the migration Bootstrap first.

No-Go rollback for the current pilot remains additive: removing `apps/mornlea-godot/`, both GDExtensions, the bundled Python runtime, the Go client-core ABI, and optional `scripts/godot` entry points restores pre-pilot production behavior. Pilot failure must not rewrite saves or default configuration. After a P7 Go, later features stay independently reversible without deleting the stable project root. Rust migration uses offline replay rather than a dual online writer; it never runs two online authorities.
