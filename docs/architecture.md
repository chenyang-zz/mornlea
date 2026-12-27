---
doc_id: architecture
doc_revision: 2026-12-26.2
language: en
counterpart: architecture.zh.md
---
# Mornlea current architecture

The [target architecture](architecture-target.md) defines the long-term runtime boundaries for server, client, and presentation ownership.

## Godot desktop client

The desktop client project root is `apps/mornlea-godot/`, organized around coarse features and a `platform/desktop` target for macOS, Windows, and Linux only. The Godot client uses pure Rust `godot-rust` (`packages/engine/crates/godot`) for both the `client` session adapter and Godot host/feature presentation nodes, with pure GDScript limited to `app/bootstrap/{bootstrap,setup_required}.gd` for missing-native diagnostics. Android, iOS, Web, and consoles are out of scope.

## 1. System overview

Mornlea consists of the Rust workspace (`packages/engine`), the Godot desktop project (`apps/mornlea-godot`), and an independent Python companion Agent service (`packages/agent`). The legacy Go workspace and the transitional `client_legacy` window and GPU crate have been retired. Rust owns authoritative simulation, protocol and transport, storage, client mirrors and prediction, the windowless numerical kernel (`engine`), and Godot presentation orchestration (`godot`). Python runs only Planner, Dialogue, and compact memory. Rust and Python cooperate only through loopback HTTP/MCP contracts (`packages/contracts/companion-agent`). There is no interchangeable second authoritative implementation.

## 2. Server authority and client mirrors

The server is the sole authority for world, player, companion, inventory, and gameplay state. Clients submit input intent, keep validated authoritative mirrors, and may make reversible predictions for local responsiveness; a prediction can never confirm a server outcome.

Authoritative state changes are settled serially through fixed phases of the server tick and then published through the protocol. Client rendering and UI consume only mirrors and local presentation state; they neither read nor modify authoritative simulation directly.

## 3. Shared Memory/TCP path

Local/in-process runs use the Memory transport and remote/loopback runs use TCP. Both reuse the same packet/codec contract (`packages/engine/crates/protocol`), login admission state machine, session assembly, and authoritative simulation (`packages/engine/crates/server`). Memory changes only the delivery medium; it does not provide a same-process privileged path around login, input validation, or server adjudication.

The server and simulation layers consume the same validated commands across both transports, so local and remote modes share behavioral semantics.

## 4. Independent companion Agent service

The companion path has the following fixed dependency and write-authority boundary:

```text
Rust Server / Agent HTTP client ──loopback HTTP v1──> Python FastAPI / LangGraph
Python MCP SDK                  ──loopback MCP v1───> Rust frozen SnapshotRegistry
Rust tick ──strict decode + current-world revalidation──> Task Runner ──> world writes
Python SQLite <──compact MemoryState CAS──> Rust companions.ai recovery mirror
```

The Rust server alone owns companion bodies, inventories, tasks/FIFO, generation, snapshots, final plan validation, and every world write. Python returns candidate Plans, Dialogue proposals, and memory results. The six MCP tools only read the 33×17×33 frozen terrain projection or perform pure candidate validation; they cannot submit `CompanionAction`. The server does not shell out to, use FFI with, or embed Python, and it does not start or supervise the Agent process.

When Agent, MCP, or provider access is unavailable, the authoritative world, existing Running tasks, and FIFO continue. New planning fails with stable `PlannerUnavailable`, and Dialogue is skipped. No failure introduces a direct-model fallback or makes a recovery mirror a normal Dialogue prompt source.

The Python service uses Python 3.12, FastAPI, LangChain/LangGraph, one Uvicorn worker, and one SQLite writer. Planner and Dialogue create a transient graph for each request and retain no checkpoint. SQLite stores only namespace lease/fencing, per-companion epochs, summary/revision/operation, and tombstone/CAS metadata; it does not store plans, tasks, FIFO, snapshots, prompts, messages, personas, lines, or proposals. Python is the runtime summary authority; the server `companions.ai` mirror is used only to reconcile after database loss or process restart.

The server and Python each cap global Planner/Dialogue runs at four, permit one in-flight request per companion with no waiting queue, and use default/hard limits of 3/5 model calls, 4/8 autonomous tools, and 30/60 seconds total duration. The snapshot registry retains at most four immutable snapshots for the caller deadline plus a five-second TTL. Cancellation immediately rejects new lookups; handlers that already acquired a view observe cancellation at bounded-loop, encoding, and response-commit checkpoints, then discard the complete result. The authoritative tick only publishes or receives bounded immutable values and performs no Agent HTTP, MCP, model, SQLite, or JSON-encoding I/O.

Terminal Dialogue first returns an uncommitted proposal. After revalidation at the tick boundary, the server creates an accepted reservation; a subsequent generation change does not revoke it. The server updates the mirror and broadcasts one line only after the matching operation/epoch CAS commit succeeds. Every active-to-inactive or inactive-to-active transition advances the memory epoch; active canonical-zero, active nonzero mirror, and inactive tombstone each have strict replay identities, while a higher epoch fences every older result. Safe shutdown stops new chat, cancels and waits for workers, freezes queues/actors, saves final state, flushes the world, releases the namespace, and then closes MCP and world storage. A save or flush failure leaves the component retryable.

## 5. Workspace and dependencies

The [Rust workspace](../packages/engine/AGENTS.md) coordinates the core crates (`domain`, `engine`, `world`, `protocol`, `storage`, [server](../packages/engine/crates/server/AGENTS.md), [client](../packages/engine/crates/client/AGENTS.md), and `godot`). Shared companion contracts live under `packages/contracts/companion-agent`, and the optional companion service lives under `packages/agent`. Production server code has no client dependency.

The independent [Python audit package](../packages/audit/AGENTS.md) checks module boundaries, runtime isolation, and documentation contracts. The [version matrix](notes/compatibility.md) lists current contract versions.

## 6. `engine`

`engine` is the sole production implementation for mesh/light, collision, raycasts, physics-tick integration, world generation, LOD shells, fluid-rule evaluation/rescan traversal, and pathfinding. The crate remains windowless, owns no authoritative world state, performs no file or network I/O, and carries no business rules such as damage, inventory, permissions, or tick orchestration.

Safe Rust callers (`packages/engine/crates/world`, `packages/engine/crates/server`, and `packages/engine/crates/client`) use the [native contracts](../packages/engine/crates/engine/src/native/AGENTS.md). External C ABI bindings (`packages/engine/include/mornlea_engine.h`, `packages/engine/crates/engine/src/ffi.rs`) and boundary tests evolve together; neither side may retain the other side's pointers after a call returns.

## 7. Retired legacy components

Both the legacy Go workspace and the transitional `client_legacy` crate (Darwin window, in-process WKWebView frontend, wgpu renderer, and `mornlea_client.h` C ABI) have been retired. Desktop presentation targets the Godot host under `apps/mornlea-godot/`.

## 8. Release units

The headless Rust server `mornlea-server` (`packages/engine/crates/server`) does not depend on windows or a GPU stack.

The Godot desktop distribution packages the Godot binary, project `.pck`, and the Rust GDExtension (`libmornlea_godot`) as one matching unit that cannot be mixed across builds.

## 9. Concurrency and data boundaries

[Architecture standards](../instructions/architecture.md) define message ownership and limits on real-time work. [Persistence](../packages/engine/crates/server/src/store/AGENTS.md) isolates disk I/O through bounded queues. Protocol, storage, and FFI entry points validate types, lengths, counts, capacity, and versions before allocation, traversal, or writes.

## 10. Behavior specifications, implementation progress, and historical design entry points

Code, tests, and [`openspec/specs/`](../openspec/specs/) define current observable behavior. Changes in progress are recorded in [`openspec/changes/`](../openspec/changes/).

[Development status](notes/progress.md) summarizes current work. [Archived changes](../openspec/changes/archive/) record historical decisions. See the [documentation index](README.md).
