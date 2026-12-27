# Mornlea architecture

Mornlea runs on three runtime components: a root Rust workspace (`crates/`), a Godot 4.8 desktop client (`godot/`), and an optional Python companion agent (`agent/`). Shared cross-language schemas live under `contracts/companion-agent/`.

For crate dependency rules, see [layers.md](layers.md). For wire, save, and C ABI rules, see [compatibility.md](compatibility.md).

## Runtime topology

```text
Godot desktop client (godot/ + crates/godot, pure Rust godot-rust)
        | typed semantic input batches and immutable PresentationFrame
        v
Rust client core (crates/client)
        | unversioned binary protocol (Memory or TCP)
        v
Rust authoritative server (crates/server) ---> Rust storage (crates/storage)
        |                                           |
        v                                           v
Rust world and engine (crates/world, crates/engine)   world files on disk

Optional Python companion agent (agent/)
        <--- loopback HTTP v1 / MCP v1 (contracts/companion-agent/) --->
        crates/server (revalidates candidates at tick boundary)
```

Rust owns authoritative simulation, binary protocol codecs, save codecs, client mirrors and prediction, the numerical kernel (`crates/engine`), and Godot presentation orchestration (`crates/godot`). Python owns only companion planning, dialogue generation, and compact memory summaries.

## Server authority and client mirrors

`crates/server` is the sole authority for world state, players, companions, inventories, combat, fluids, and persistence. The server settles authoritative mutations serially through fixed tick phases and publishes validated protocol frames.

`domain::DimensionFacts` is the single rules table for each dimension's height range, logical height cap, sky light, skybox and fog style, precipitation permission, coordinate scale, and bed use. Server rules read the table directly. Environment presentation records pair the confirmed world state with the player's dimension, so the client derives the same rules without a wire change. Terrain shading applies the dimension's sky light as an ambient floor so enclosed dimensions stay visible under solid roofs while the Overworld keeps baked per-block sky light.

`crates/client` submits player input intent, maintains confirmed mirrors of authoritative observations, and runs reversible local prediction for responsiveness. Client prediction never confirms a server outcome, alters chunk revisions, or changes inventory truth. When the server rejects an input, `crates/client` discards the rejected state and replays remaining pending inputs against the confirmed mirror.

## Shared Memory and TCP transport

In-process runs use the Memory transport and network runs use TCP. Both transports use the same `crates/protocol` codecs, login admission state machine, session assembly, and `crates/server` simulation path.

Memory changes only byte delivery. It provides no privileged bypass around login admission, sequence validation, or server tick adjudication.

## Numerical kernel and C ABI

`crates/engine` is the sole production implementation for section meshing, lighting, collision queries, raycasts, physics tick integration, procedural world generation, distant LOD shells, fluid evaluation and rescan traversal, and pathfinding. It is windowless, performs no disk or network I/O, and holds no authoritative world or session state.

Workspace crates (`crates/world`, `crates/client`, and `crates/server`) call the safe Rust facade in `crates/engine/src/native/`. External C callers bind `crates/engine/include/mornlea_engine.h`, implemented in `crates/engine/src/ffi.rs`. Every C ABI entry point contains Rust panics, checks pointers, lengths, alignment, overlap, and output capacity before accessing memory, writes no partial output on error, and retains no caller pointers after return.

## Godot desktop client and feature host

`godot/` is the desktop client root for macOS, Windows, and Linux. Mobile, Web, console, touch, and sensor targets are out of scope. In the current phase, the client targets the [CPU-only runtime](../godot/README.md#cpu-only-runtime) with software rendering.

`crates/godot` uses `godot-rust` (`0.5.6`, `api-4-8`) to implement `MornleaClientBridge`, `MornleaAppRoot`, `MornleaFeatureHost`, and native presentation feature nodes under `crates/godot/src/host/` and `crates/godot/src/features/`. Production GDScript is limited to `godot/app/bootstrap/bootstrap.gd` and `godot/app/bootstrap/setup_required.gd` for missing-native diagnostics. Embedded Python (`py4godot`, bundled CPython, or `.py` and `.pyi` files inside `godot/`) is forbidden.

`godot/config/feature_catalog.tres` lists coarse `feature.tres` manifests explicitly rather than scanning directories. `MornleaFeatureHost` runs a deterministic lifecycle:

1. Validate the catalog and required semantic families.
2. Instantiate features in sorted dependency order.
3. Run `validate_feature` and `bind_host` on each feature node.
4. Call `activate_feature` for the current session epoch.
5. Call `reset_feature` on reconnect, and `deactivate_feature` in reverse dependency order on teardown.

A required feature failure stops activation and rolls back already active features in reverse order. An optional feature failure disables only that feature and its dependents.

## Ten semantic families and failure semantics

`crates/client` publishes one immutable `Arc<PresentationFrame>` per validated step, tagged with `session_epoch`, `confirmed_revision`, and `frame_index`. Native Rust feature nodes consume that frame directly inside `crates/godot` without Godot Variant marshaling. Ten logical semantic families cover client presentation:

| Family | Direction | Contents |
| --- | --- | --- |
| `session` | client to host | Connection phase, session epoch, player identity, and terminal reason |
| `input` | host to client | Ordered typed semantic actions, container tokens, ray intent, and receipts |
| `terrain` | client to world feature | Dimension, near-section and far-tile keys, visibility, revision, mesh and light references, upserts, and removals |
| `actors` | client to actor features | Stable entity kind and ID, dimension, transform, velocity, animation, and spawn, update, or despawn order |
| `player-view` | client to player feature | Confirmed and predicted pose attribution, look target, movement state, correction markers, and mining state |
| `inventory-ui` | client to UI feature | Selected slot, item stacks, open container reference, crafting and furnace state, and rejection or close outcomes |
| `world-ui` | client to UI feature | Time, weather, survival vitals, chat, companion task state, and interaction prompts |
| `audio-cues` | client to audio feature | Cue ID, provenance, spatial flag, playback parameters, and epoch-scoped deduplication key |
| `lifecycle` | client and bridge to host | Epoch open, reset, close, and resource invalidation order |
| `diagnostics` | client and bridge to host | Queue high-water marks, rejected-work counters, producer identity, and frame correlation |

Boundaries classify errors into twelve stable failure categories: `InvalidInput`, `IncompatibleVersion`, `InvalidState`, `StaleEpoch`, `StaleRevision`, `Capacity`, `Timeout`, `Cancelled`, `Disconnected`, `Unavailable`, `Io`, and `Internal`.

Every boundary validates identity, declared counts, byte bounds, field ranges, epoch and revision ordering, and required capacity before mutating state or publishing output. A failed batch has no partial effect. Terrain removals precede section-key reuse, and late mesh completions with mismatched epochs or revisions are discarded.

## Optional companion agent

The companion agent (`agent/`) runs as an independent local process with fixed authority boundaries:

```text
crates/server HTTP client  -- loopback HTTP v1 --> agent/ (FastAPI + LangGraph)
agent/ MCP client          -- loopback MCP v1 ---> crates/server frozen SnapshotRegistry
crates/server tick         -- strict decode + revalidation --> Task Runner --> world writes
agent/ SQLite store        <-- compact MemoryState CAS ------> crates/server companions.ai mirror
```

`crates/server` owns companion bodies, inventories, task queues, generations, frozen snapshots, plan revalidation, and every world write. `agent/` returns candidate plans, dialogue proposals, and compact memory updates. Its six MCP tools only read the frozen 33x17x33 terrain snapshot or perform pure candidate validation. `crates/server` never shells out to, embeds, or supervises Python.

When the agent, MCP endpoint, or model provider is unavailable, the world, active running tasks, and queued tasks continue unaffected. New planning fails with `PlannerUnavailable`, and dialogue is skipped without falling back to a direct model call.

`agent/` runs on Python 3.12 with FastAPI, LangChain, LangGraph, one Uvicorn worker, and one SQLite writer. Each Planner or Dialogue request creates a transient graph with no checkpoint retention. SQLite stores only namespace leases and fencing tokens, per-companion epochs, summary revisions and operations, and tombstone CAS metadata. It never stores plans, tasks, snapshots, prompts, chat messages, personas, or credentials.

Bounded execution limits apply on both sides:

- At most 4 concurrent global Planner and Dialogue runs, and 1 in-flight request per companion with no waiting queue.
- Model calls default to 3 (hard limit 5), autonomous tool calls default to 4 (hard limit 8), and request duration defaults to 30 s (hard limit 60 s).
- The frozen snapshot registry retains at most 4 immutable snapshots for the caller deadline plus a 5 s TTL.

Terminal dialogue returns an uncommitted proposal. After tick-boundary revalidation, the server reserves the proposal, commits the matching operation and epoch through CAS, updates the `companions.ai` recovery mirror, and broadcasts one chat line. Every active-to-inactive or inactive-to-active transition increments the memory epoch so higher epochs fence stale results. Safe shutdown stops new chat, cancels and joins workers, freezes actors, saves state, flushes world files, releases the namespace lease, and closes MCP and storage.

## Concurrency and release units

Cross-thread messages and buffers are immutable after send. Blocking disk, network, agent, and GPU work stay off tick, render, and network paths. `crates/server/src/store/` isolates disk writes behind bounded queues and an exclusive `world.lock` file lease.

Mornlea ships two matching release units:

- The headless Rust server `mornlea-server` (`crates/server`), with no window or GPU dependencies.
- The Godot desktop bundle (`mornlea.x86_64`, `mornlea.pck`, and `libmornlea_godot`), packaged and distributed as one matched unit.
