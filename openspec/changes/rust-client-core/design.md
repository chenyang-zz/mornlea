## Context

The existing Rust Godot extension originally dynamically loaded a pilot Go client-core while the Godot host consumed typed semantic views. F1 and the accepted F2 protocol/session contract are prerequisites; this stage replaces client runtime ownership without turning pilot code into the final architecture. Under the approved pure-Rust Godot architecture, Py4Godot and embedded CPython have been removed from `apps/mornlea-godot`: Godot host orchestration and feature presentation live in pure Rust `godot-rust` `#[derive(GodotClass)]` nodes in `packages/engine/crates/godot` (`MornleaClientBridge`, `MornleaFramePacer`, `MornleaAppRoot`, `MornleaFeatureHost`, and feature nodes), and only `app/bootstrap/{bootstrap,setup_required}.gd` remains as production GDScript for missing-native diagnostics. The standalone companion Python Agent service (`packages/agent`) remains external and unaffected.

The [target runtime interface map](../../../docs/runtime-interface-architecture.md) assigns C1 session, C2 presentation and G1 bridge/registry after F2 S2, with target V1 families consumed by later features. Each shared boundary requires its own compile-ready contract landing and accepted SHA before disjoint consumers start; the Godot registry and real integration have serial owners. Planned facade signatures and logical family names do not imply a present Rust client-core or numeric ABI descriptors.

## Goals / Non-Goals

Preserve typed presentation behavior while moving sessions, mirrors, prediction and frame production to Rust. Do not expand Go core behavior, migrate complete terrain/UI/actors/audio features, transfer tracked visual producers, delete the legacy renderer, or switch defaults.

## Decisions

### Rust core and adapter direction

Add `packages/engine/crates/client_core/` with dependencies on F1 protocol/domain and `engine`; it must not depend on the Godot adapter, server implementation, Python or GPU host. Existing `godot` depends on the Rust core through a safe Rust-facing API and remains sole owner of Godot conversions, feature negotiation and boundary failure translation. Client and server may share contracts, never mutable authority.

Keep the old Go dynamic-library path as an explicitly selected pilot/rollback adapter while comparing offline; never automatically fall back after a Rust core failure. The old Go core ABI and `client` ABI v19 are separate surfaces and remain until their independent retirement evidence exists.

### Semantic continuity

Move the meaning of the current Go `FrameSnapshot` and typed input/view families into Rust records; do not freeze Go internal layouts as the final contract. One session epoch and one confirmed frame revision cover every sampled view. Rust owns network decoding, mirrors, correction, mesh scheduling and capacity/revision policy. The pure-Rust `godot-rust` host (`MornleaFeatureHost` and feature `GodotClass` nodes in `packages/engine/crates/godot`) applies typed views in bounded batches and owns presentation resources. Unsupported family negotiation fails closed.

Establish an inventory of frame/input/world/entity/UI/cue families under `testdata/runtime-migration/client/`, mapping each current source to Rust tests and required P8–P11 consumers. The [typed family and capacity packet](plans/02-family-schemas.md) fixes the ownership, provenance, identity, byte accounting and split-family assembly rules for the compile-ready contract. Publish versioned family contracts; leave new visual features disabled until their own changes pass. No production GDScript beyond `app/bootstrap/{bootstrap,setup_required}.gd`, no embedded Python or Py4Godot, and no raw wire/save access from presentation features are introduced.

### Thread and lifecycle ownership

Keep bounded queues and immutable publications between session, preparation and main-thread application. Declare reset, reconnect, overflow, drop/upsert and shutdown semantics before implementation. The adapter releases feature consumer references before destroying Rust core resources; panic handling never unwinds into the host. Test repeated create/reset/destroy with queued work without a graphics device, then qualify the real headless Godot native lifecycle separately. The existing `make godot-smoke` validates startup/teardown markers but does not establish a Rust-backed session. Extend the lifecycle harness with explicit Rust producer/revision selection, live create/reset/reconnect/destroy and queued work; fail when only engine startup passes or a stale/Go producer is selected. Rebuild the tested native artifacts and bind their identities to the report.

### Evidence and rejected alternatives

Use offline Go transcripts for parity and F2 integration for local/remote behavior. Screenshots do not prove prediction, ordering or cancellation. Recreating feature-layer wire decoders, embedding Python/Py4Godot, or preserving a Go runtime fallback would retain the wrong owner. Calling Rust per cell instead of semantic batches violates the bounded bridge direction.

## Risks / Trade-offs

- Typed APIs can match shapes but differ in ordering → compare semantic observations across epochs and correction paths.
- Changing the native link can break packaging → record producer/bridge identity and defer exported release closure to P13; qualify source-tree native loading and failure behavior at the separate real-process gate; the current code-only batch proves only its allowed code-level checks.
- Client-core migration may expose visual differences → retain candidates under existing pilot rules and diagnose semantics; any tracked update waits for a separate feature handoff.

## Migration Plan

Accept F1 and F2 session contracts; inventory families; implement sessions and state, prediction, preparation/publication and lifecycle in separate tested nodes; adapt the Rust Godot bridge; run replay and real Rust-server integration. Publish F3 completion and family versions to P8–P12. Rollback selects the previous pilot/legacy release as a whole without extending it with new features. F3 does not retire the Bootstrap; P14 must first provide qualified native diagnostics.

## Dependencies

[Dependencies](plans/03-parallel-readiness.md) · [Technical details](plans/04-refined-nodes.md) · [Foundation](../archive/2026-10-08-rust-runtime-foundation-acceptance/proposal.md)

Supporting declarations and packet-to-owned-value mappings are fixed in [05-supporting-values](plans/05-supporting-values.md). Task observations have no invented task ID/generation; container revision is local attribution; absent actor associations stay absent. The checked drop inverse is private C2, preserving the full admitted i32 chunk range through checked i64 arithmetic and exact finite f64 coordinates, without narrowing or rejecting a source-valid identity.

## Approved code-only execution scope

> **Historical pre-cutover note:** The code-only execution scope and verification boundary below were approved on 2026-10-01 prior to the pure-Rust Godot host cutover, when `apps/mornlea-godot` still hosted features in `feature_host.py` via Py4Godot. Under the current approved architecture, Py4Godot and embedded CPython are removed, host and feature nodes live in pure Rust `godot-rust` (`packages/engine/crates/godot/src/host/` and `src/features/`), and only `app/bootstrap/{bootstrap,setup_required}.gd` remains as production GDScript.

The following decisions were approved in the written-spec review on 2026-10-01. The [concrete code-only handoff](plans/07-code-only-implementation-handoff.md) supplies execution detail without claiming implementation or closing deferred gates.

## Purpose and agreed scope

Deliver the next genuinely unstarted client integration: the complete standalone Rust semantic client core, its safe Rust-to-Godot code adapter, and the Python feature host migration. The selected approach is the complete scope, implemented in dependency-ordered, separately reviewable stages. The user approved this scope and the responsibility boundary in conversation. The user approved this written specification on 2026-10-01; the detailed implementation plan is a separate review artifact.

This is planning only. No product code, tests, engine runs, scenes, models, or renderer changes have been performed for this document. The final planning documents are to be committed and pushed on a new independent Mornlea documentation branch. The running Rust server task remains on its own branch and thread. The user's latest direction is to finish planning and leave ZCode out of this task. The final GLM5.3 handoff is portable and tool-neutral for the user to supply to their chosen implementation tool; no installation, login, external-agent submission, or development launch is included.

The future implementation batch includes:

- All C1 client responsibilities: client-side nonblocking transport admission and I/O queues, session/login, confirmed mirror, semantic input, prediction/correction, bounded CPU preparation, reset/reconnect/close
- All ten C2 semantic families and one atomic frame publisher
- G1 producer-scoped descriptors, safe core token ownership, checked argument/result conversion, and the Rust producer adapter code
- Python host ownership of one core step and one frame pull per tick, with symbolic family negotiation and dependency-ordered activation/rollback
- Automated Rust, replay, Python unit, source/static, and audit checks that do not launch Godot

The future implementation batch excludes:

- The existing Rust F2 server task, including service entry, chunk encoding/publishing/unloading, and its full server acceptance
- Opening or launching Godot in any mode, including editor, foreground, headless, smoke, or a process spawned indirectly by a test runner
- Scene edits, renderer/model/resource realization, visual baselines, screenshots, and P8–P11 feature implementation
- Default-client switching, release packaging, merging, deployment, or implicit Go fallback

Real Godot/Python process qualification, renderer/visual qualification, full real F2/C1/C2/G1 integration, and F3 stage closure remain deferred. They are not the completion criterion for the code-only GLM batch. Their absence must remain visible in evidence and task status.

The narrower login-to-terrain/player slice was not selected: it would give an earlier partial proof but require an explicit exception to all-family assembly readiness and leave the rest of the requested handoff incomplete. Contract-only work was not selected: it minimizes collision with moving server work but postpones the core-to-host path. The complete staged scope preserves the selected architecture and source-family inventory without pretending the deferred runtime gates passed.

## Source authority and existing state

The reviewed revision has no `client_core` crate. The workspace contains the existing engine/client/Godot/domain/protocol/storage/server crates, and all 41 F3 tasks are unchecked. The target architecture is already selected in the repository; this document scopes its next implementation rather than proposing a replacement architecture.

Read the existing source packets as the exact contract, not as proof of implementation:

1. [C1 C2 contract and dispatch graph](https://github.com/chenyang-zz/mornlea/blob/5994fa26937f68669bbcc2ca2be9bf36bb45a0ef/openspec/changes/rust-client-core/plans/00-client-contract.md)
2. [Bounded worker packets](https://github.com/chenyang-zz/mornlea/blob/5994fa26937f68669bbcc2ca2be9bf36bb45a0ef/openspec/changes/rust-client-core/plans/01-client-slices.md)
3. [Typed family schemas](https://github.com/chenyang-zz/mornlea/blob/5994fa26937f68669bbcc2ca2be9bf36bb45a0ef/openspec/changes/rust-client-core/plans/02-family-schemas.md)
4. [Direct accepted predecessor register](https://github.com/chenyang-zz/mornlea/blob/5994fa26937f68669bbcc2ca2be9bf36bb45a0ef/openspec/changes/rust-client-core/plans/03-parallel-readiness.md)
5. [Refined nodes](https://github.com/chenyang-zz/mornlea/blob/5994fa26937f68669bbcc2ca2be9bf36bb45a0ef/openspec/changes/rust-client-core/plans/04-refined-nodes.md)
6. [Supporting owned values](https://github.com/chenyang-zz/mornlea/blob/5994fa26937f68669bbcc2ca2be9bf36bb45a0ef/openspec/changes/rust-client-core/plans/05-supporting-values.md)
7. [Exact G1 facade](https://github.com/chenyang-zz/mornlea/blob/5994fa26937f68669bbcc2ca2be9bf36bb45a0ef/openspec/changes/rust-client-core/plans/06-godot-facade.md)

The direct predecessor register controls readiness; refined child packets replace retired parent nodes. Supporting-value and exact facade packets complete or supersede loose older declarations. If current accepted source differs, the controller resolves the contract discrepancy and records a new accepted identity before dispatching affected consumers.

F1 has historical zero-gap acceptance at `d042982d33bb1694d768b75b01c297bd02534a08`, with 112 supported points and 1,434 cases. F2 common S2, Memory, and TCP are checked at the reviewed revision. Its ledger records joint local/remote S2 acceptance at `756937af` with 16 parity cases and 81 full crate cases. These are historical recorded results, not checks rerun for this plan. The F3 ledger's prose saying S2 is pending is stale. Implementation entry must re-bind the latest actually accepted common-plus-both-adapters S2 source/evidence; preliminary F3 work does not wait for full F2 closure. Final F3 node 3.4 does wait for F2 node 4.2.

The existing Memory/TCP implementations are server adapters. They do not establish that a client connector exists. The new client core still owns its connector port and client-side bounded I/O implementation.

Preserve protocol v45, player/chunk v9, metadata v6, companions v5, hostiles v2, passives v1, engine ABI v11, renderer client ABI v19, and scenario v23. Pilot core ABI 1.1 is a distinct explicit rollback surface. Semantic C2 major/minor and producer-scoped G1 descriptors are not wire or renderer ABI versions. Unsupported required major/minor fails before feature creation; no compatibility coercion silently changes identity, absent fields, or ownership.

## Responsibility boundaries

`client_core` is an independent Rust crate depending on accepted `protocol`, `domain`, and `engine` APIs. It must not import the server implementation, Godot, Python, GPU code, or the Go pilot. It owns authoritative client observations and their confirmed mirror, local input admission, reversible prediction, CPU preparation, semantic projections, and immutable publications.

`godot` owns the G1 boundary: native capability negotiation, a private core arena, stale-token rejection, checked conversion, complete owned value copies, and lifetime/panic containment. It calls safe Rust C1/C2 directly in Rust mode. It does not derive protocol meaning, assign input sequences, duplicate container authority, or dynamically load Go in Rust mode. Old `session_*` methods remain only on the explicitly selected pilot path.

The pure-Rust Godot host (`MornleaAppRoot` and `MornleaFeatureHost` in `packages/engine/crates/godot/src/host/`) owns presentation dispatch. It collects semantic feature input, submits through the facade, performs exactly one `step` and one `pull_typed_frame` for each host tick, validates the whole successful frame and required descriptors, and distributes the same owned frame to feature `GodotClass` nodes in dependency order. Features apply the validated typed frame only; they do not mutate the shared frame, drive the session, parse packet bytes, or retain borrowed core storage. Derived presentation resources remain feature-owned.

(Historically, at the 2026-10-01 pre-cutover source, `feature_host.py` looped over feature `drive_session` methods and took the first feature's `pull_typed_frame`; that ownership reversal was first fixed in the pre-cutover Python host and subsequently ported into pure Rust `MornleaFeatureHost`.) Preserve the existing required-feature reverse rollback and dependency-ordered activation, and optional-feature disable reasons. This batch does not enable the 14 reserved manifests or qualify actual feature resources.

## C1 transport session and lifecycle

The public safe client surface remains `new`, `connect`, `submit_input`, `step`, `snapshot`, `reset`, and `close`, with the existing `ClientEndpoint` operation signatures. `snapshot(epoch)` returns an immutable `Arc<PresentationFrame>`. Constructors and work budgets have checked private fields and read-only accessors.

`Endpoint` is `Memory { connector_id: NonZeroU64 }` or `Tcp(SocketAddr)`. Memory connectors resolve through an injected native registry, never a server dependency or external script callback. TCP uses a checked numeric IP/socket address, with no blocking DNS lookup. A connector has nonblocking `try_connect`, `poll`, `try_send`, and `close`; `TransportPoll` is `Pending`, `Connected`, one complete framed v45 packet, or `Closed(ClientError)`. A private ticket includes the nonzero launch generation. Old tickets are invalid after reset/close.

The TCP provider owns bounded worker/queue resources. Network reads, waits, external host I/O, and GPU work never block `core.step`. Both client transport paths feed the same observation and outbound ownership model. `try_send` admits a complete framed command on success; `Capacity` or `Io` retains the entire outbound head for retry or terminal handling. Fragmented TCP input is assembled under the accepted protocol body limit before the normal decoder/admission path.

The core has one mutable state owner. Transport/preparation workers own only their bounded queue/job allocations and return complete immutable results; they cannot mutate the mirror, input admission owner, or published frame. Queue locks and native waits must not span decoding, projections, frame construction, or callbacks. A reset cancels by epoch/generation before replacement and releases stale results exactly once. Any shutdown/join work that would wait on external I/O stays outside the core's synchronous hot path. Deterministic tests control completion order rather than depending on sleeps or scheduler luck.

`connect` returns a nonzero epoch for pending admission. Only `step` advances the session through validated observations. The phases are `Disconnected`, `Connecting`, `Handshaking`, `Admitted`, and `Closing`; transitions obey the accepted state machine, with one terminal publication. The injected monotonic clock enforces the accepted 5-second hello and 10-second login policy unless re-bound accepted S2 changes it. Input receipts report local admission, never server success.

Reset invalidates queued input, transport tickets, prediction journals, preparation jobs/results, and native handle generations before the next epoch becomes visible. Old completions cannot enter the new mirror/frame. Close is idempotent. Consumers release before providers/native resources. A late callback or duplicate release is rejected or ignored with exactly-once ownership accounting.

## Input admission and confirmed state

The semantic input set is closed to these twenty actions: `PlayerInput`, `PlaceBlock`, `Resync`, `SelectHotbar`, `OpenContainer`, `TillSoil`, `BoneMeal`, `CollectWater`, `PlaceWater`, `MoveInventory`, `MoveCrafting`, `MoveContainer`, `CloseContainer`, `DropSelectedItem`, `TakeCraftingOutput`, `EquipArmor`, `MovePartial`, `QuickMove`, `DropStack`, and `Chat`. Reconcile the actual F1 public parts/getters and every accepted discriminant before freezing declarations. `KeepAliveReply` is session-generated only. Device scan codes and focus policy remain outside C1.

An `InputBatch` carries epoch plus zero to 128 checked actions. `validate_batch` is read-only. It checks phase, epoch, action fields, finite/ranged values, text, local view tokens, encoded sizes, journal demand, and queue demand. One admission owner atomically reserves and commits outbound records, journal entries, and contiguous local sequences. Validation, encoding, allocation, arithmetic, token, or capacity failure consumes no sequence and enqueues no part of a batch.

Empty semantic input is `Noop`. Chat is unsequenced and uses no prediction journal entry. Input/chat/input commits exactly two contiguous sequences plus one chat. Device-neutral input behavior remains the separate P11 adapter concern.

`ContainerToken` carries epoch, the unchanged accepted Furnace/Chest `ContainerRef`, and local confirmed-revision attribution. Crafting uses a separate `CraftingViewToken` with epoch/revision/size, with no fabricated workbench reference or generation. Required, absent, irrelevant, stale, closed, or mismatched tokens are checked for every action/region combination. Presentation feature nodes never duplicate this authority.

One complete accepted authoritative observation updates a staging mirror, then atomically swaps it and increments local `ConfirmedRevision` once. Its optional source tick is separate. `ForgetChunks` has no tick to invent. Duplicate, backward, malformed, ambiguous, old-epoch, and old-generation observations preserve prior accepted state. Despawn/remove precedes identity reuse. Prediction starts from the confirmed player state, discards acknowledged entries, and replays remaining journal entries in sequence through the accepted numerical facade and frozen tolerance.

## C2 publication and provenance

All ten logical families start at major 1/minor 0: `session`, `input`, `terrain`, `actors`, `player-view`, `inventory-ui`, `world-ui`, `audio-cues`, `lifecycle`, and `diagnostics`. Exact fields, unions, source mapping, units, and bounds are the typed family and supporting-value packets linked above. There is no worker-local extension of their public schema.

Completeness means every accepted family contract/provider is implemented and every required descriptor is present, not that every family has a nonempty record on every tick. Empty records are legal only where the accepted schema permits them. Pending login cannot synthesize actor/world/player observations to fill a family. A later optional framed extension may be skipped only through its declared length and compatible minor rules; that does not relax G1's current exact-field dictionary validation.

One frame owns layout version, epoch, confirmed revision, local frame index, and its families. Every record has epoch/revision, optional source tick, and `Upsert`/`Remove`. The validator checks every child, identities, required families, duplicates, finite numbers, record counts, full owned byte totals, and compatibility before the publisher makes one `Arc` swap. A failure preserves the old frame and frame index. Local publication may advance frame index without increasing confirmed revision. At revision zero, only pending/session/lifecycle/diagnostics/local-input records allowed by the accepted contract may appear.

Actor identity remains a closed tagged union of Player/Drop/Hostile/Passive/Projectile/Companion identities. Missing source fields remain absent. Hostiles have yaw without fabricated pitch; passive state has no lure marker; CombatHit does not identify an attacker/projectile; companion task observations belong to ChatEvent-derived world UI. Task states are the actual Started/Progress/Completed/TimedOut/Stopped/Failed union, with no invented task ID, generation, percentage, Pending, or Running. Container revision remains local attribution, not a wire field.

Drop positions preserve the full accepted i32 chunk range and raw dimension. Compute `chunk * 16 + local` in i64 and convert directly to finite f64; do not narrow to i32 or reject a source-valid extreme coordinate. In particular, maximum i32 chunk x maps to 34,359,738,352. The detailed supporting-value rule supersedes older general prose suggesting rejection and the Go narrowing wrap. Block index 98,304 and above is invalid.

Audio provenance is `Confirmed { ObservationKey, optional actual event ID }`, `Predicted { input sequence }`, or `Local { local event sequence }`. Dedup is epoch/provenance-scoped. Do not invent a universal event ID. Only footsteps/snow use predicted cues; combat/place/world outcomes remain confirmed. Device absence does not alter semantic cue generation.

Terrain keys distinguish near sections from far LOD tiles, and visibility must match. Bounded preparation consumes owned Near/Far jobs, returns the complete original job on admission rejection, retains FIFO remainder, and rejects stale epoch/generation/content/seed results. The resource arena retains immutable geometry with `Arc`; safe Rust-only `prepared_resource(key)` returns geometry for native realization inside `packages/engine/crates/godot`. Feature views receive only the bounded key/reference contract. Far-ring scheduling, distance/x/z ordering, static precharge, and native numerical facade are source-defined. P8 resource realization remains deferred.

## Capacity and error policy

Existing source ceilings include 128 semantic input actions, 4,096 work items per step, and the protocol's 2 MiB body cap. Proposed 4,104 queue records, 8 MiB queue bytes, 4,096 pending preparation results, 64 MiB preparation bytes, and 8 MiB complete frame bytes are not measured facts or accepted defaults yet. The inventory stage measures every supported replay's high-water and complete owned bytes; the contract stage freezes compatible limits and cap-plus-one behavior. The existing maximum world batch is 4,325,408 bytes, so a 4 MiB complete frame cap is invalid.

Work budgets are item ceilings, not unmeasured millisecond guarantees. Zero-work steps retain accepted FIFO work; the 4,097 request rejects before dequeue. Backpressure cannot coalesce away input, removal, acknowledgments, or terminal state. Measure step cost and preparation high-water against fixed replay/fixture identity in external test evidence without adding undeclared diagnostics fields or claiming a new FPS target. Total-frame accounting and the maximum aggregate world batch are distinct from the per-packet 2 MiB protocol-body limit.

Byte accounting includes scalars, headers, union and optional tags, text, vectors, resource keys, queue-held and worker-held preparation allocations, and actual owned registry/parameter allocations. Shared Arc allocation ownership is counted once; separately allocated equal payloads are separate. Checked arithmetic must fail before partial state changes. Any supported replay exceeding a proposal requires one controller-owned versioned contract revision before consumers proceed.

Errors are closed to `InvalidInput`, `IncompatibleVersion`, `InvalidState`, `StaleEpoch`, `Capacity`, `Timeout`, `Disconnected`, `Io`, and `Internal`. A native panic maps to `Internal`. Overflow, stale work, and malformed input never permit a partial enqueue, partial mirror commit, or partial frame publication.

## G1 facade and host contract

The exact exported methods are `open_core`, `connect`, `submit_typed_input`, `step`, `pull_typed_frame`, `family_table`, `reset`, and `close`. Their complete arguments/results are the exact facade packet linked above. No silent alias is added to avoid migrating the host.

Every result is exactly `{ ok, value, error }`, with null error on success and null value on failure. Error details use the registered class/resource/limit/observed vocabulary. All u64 values, including epochs, revisions, generations, counts, and u64 maximum, use canonical checked decimal strings across G1. UUID values use 32 lowercase hex digits; digests use fixed-length lowercase hex. Floats are finite; missing/extra fields, unknown tags, incompatible layout, malformed identifiers, and incorrect option shape fail before a core call.

`CoreToken` is a nonzero u32 slot plus decimal-text u64 generation in a private bridge arena, never a pointer. A stale generation fails before access. Repeated close of the same issued token succeeds without another release. Submit decoding validates the complete batch, calls C1 exactly once on success, and calls it zero times on failure. Pulled Godot values are owned copies, with no retained Rust borrow.

Producer `rust-client-core` assigns numeric IDs 1–10 in the ten-family order above. The pilot's IDs 1–8 are a separate producer table, not the meanings of Rust IDs. Resolve symbolic logical names before feature instantiation and reject duplicate/unknown keys, duplicate IDs within a producer, wrong major, unsupported required minor, and missing mandatory family. Registry/catalog/bridge/host edits have one serial owner.

## Code-only verification and deferred qualification

The implementation plan must distinguish three kinds of evidence:

1. Contract evidence: compiling checked declarations and an executing deterministic consumer double. This does not accept a real provider.
2. Provider/code-integration evidence: real Rust core behavior against replay fixtures; actual C1 with the engine-independent adapter validation/copy/lifetime routines used by exported methods; and actual production FeatureHost logic with only its py4godot shell stubbed. This does not accept native Godot marshalling or an engine process.
3. Deferred runtime evidence: native Godot values/real bridge, embedded Python release behavior, rebuilt 100 actual process cycles, renderer/visual tests, and full F2/C1/C2/G1 integration.

Keep validation and owned intermediate conversion routines testable without Godot; exported methods must use those same routines. Do not replace them with dictionary-only test doubles or claim native marshalling passed. The exact Godot conversion layer is compile-checked here and runtime-qualified later.

The existing `feature_contract_check.py` and `bridge_host_check.py` are Godot Node scripts, so their execution is prohibited in this batch. Add an engine-free host unit harness rather than launching those scripts. It must exercise one step/pull, same-frame dispatch, failure retention, symbolic negotiation, required rollback, optional disable behavior, stale generation, reset, and idempotent close in the actual production host logic.

At the reviewed source, `make godot-project-check` invokes source-only `validate-project.sh`, and `make godot-capability-check` invokes a Python registry checker. Their callees must be re-inspected on the implementation SHA before execution. `make godot-python-check` invokes static/unit tooling without Godot, but requires the existing pinned embedded macOS Python runtime and locked environment. If absent, report that exact gate as blocked; do not build/start Godot or substitute another interpreter as proof of the same gate.

Rust/Go/audit commands also require a callee review for hidden engine launch or unrelated implementation. Discover every selected test filter and record nonzero cases. A compiling target, empty filter, stale binary, synthetic source, or Go-only transcript is not acceptance of a real Rust provider.

Fault injection must cover fragmented/truncated/oversized packets, phase/version rejection, deadline immediately before and at expiry, duplicate/out-of-order observations, transport Capacity/Io before send, failed encoding/allocation/checked arithmetic, queue and full-owned-byte cap plus one, stale tickets/tokens/results after reset, duplicate release, a caught native panic, mixed revisions, missing family, and required/optional feature activation failure. Assert unchanged prior frame/index/mirror/sequence/queue where each owner requires atomic rejection, plus exactly-once terminal/release and zero retained stale work. Preserve diagnostics producer/source/contract identity and owner-maintained bounded counters; saturation is reported as incomplete evidence rather than wrapping.

Use the actual read-only Go implementation only for semantics it really represents. Runtime correction oracles select `Predict`, not `Prediction`. Remote-player presentation Entity tests do not prove every actor mirror; companion/drop/hostile/passive/projectile cases need their actual mirror/transcript oracles. Audio Cue tests prove PCM synthesis, not provenance; provenance requires cue-selection/step transcripts and the real Rust family tests. Extreme drop geometry uses the checked mathematical source contract rather than reproducing Go's narrowing wrap. Freeze numerical tolerance from accepted F1, never a worker-selected epsilon.

For this code-only batch, dependent code work may proceed after its actual safe contract and code-level predecessor tests pass, while an engine-dependent qualification remains explicitly pending. That is a scoped staging decision, not permission to check off an original node whose full prescribed acceptance has not occurred. Record implemented code, allowed checks, blocked checks, and deferred checks separately. In particular, 3.3c, 3.4, and F3 full closeout remain open; 3.3b's real bridge acceptance is deferred.

## Comprehensive-review repair decisions

Review of `b383673e383dcf1f6177998854e4752a28304a2b` invalidated the earlier complete-code claim. The user requested repair of the confirmed defects. [08-review-repairs](plans/08-review-repairs.md) records the controller-owned decomposition, owner files, regression oracles and unchanged runtime exclusions. Affected original tasks are reopened; native release, real process cycles and full real F2 integration remain pending.

The selected repair composes the accepted owners through the actual endpoint. Terrain preparation becomes a staged reference transaction whose commit follows complete-frame acceptance; partial provider validation remains separate. Actual retained observations and provenance metadata are bounded; arbitrary confirmed audio IDs are never silently evicted. Prediction failures stage all owner state before replacement. LifecycleOwner is the sole epoch/release authority; the unchanged reset result exposes the fresh epoch only, with old consumers released before reset and dying records internally validated/consumed before the new Open. CPU geometry is produced by the accepted native numerical facade. Native input and host frame validation preserve the exact frozen G1 schema.

Prompt position-to-block data now exists in the confirmed owner. [Packet16](plans/16-prompt-repair.md) completes the code-only prompt with actual dimension and current target stamps; original runtime qualification remains separate.

## Authorized runtime qualification round

On 2026-10-11 the user requested completion of the explicitly outstanding native,
100-process, real F2 integration and closeout gates. The earlier no-Godot batch
is historical. [Packet17](plans/17-runtime-qualification.md) resolves the native
Dictionary/Array representation, shutdown retry, actual provider fixtures,
loopback-only sandbox and immutable artifact evidence. No C1/C2/G1 schema, runtime
default, production server composition, save/wire version or product feature changes.

The refined dependency register's F2:4.2 prerequisite is now checked at the local
F2 stage acceptance. F3 qualifies the real library providers at its current source;
it does not accept separately pending whole F2 executable/gameplay composition.
Shared runtime contracts are unchanged, so no extra interface landing is needed.

## Completion-review decisions

[Packet18](plans/18-completion-review-repairs.md) refines the existing source freshness, retention and stable-failure requirements. The existing confirmed ingress stages private per-live-identity watermarks and suppression metadata; original packet ordinals and accepted fixed live ceilings are preserved. PlayerState stale facts are ignored, remote/companion stale state batches remain strict, and hostile/passive/projectile stale state members are individually suppressed. Drops retain their accepted upsert semantics. All capacity refusal is atomic and typed, with no silent eviction. The Godot feature host reports one bounded latest failure alongside its existing status accessors without log I/O or retained failure history (originally implemented in pre-cutover `feature_host.py` and preserved in pure-Rust `MornleaFeatureHost` after the cutover). No public core/bridge contract, protocol, save, ABI, dependency, authority or default changes.

## Final qualification outcome

Runtime source `2cea2020091168ea5a6845517bc49ccbdbae0268` passed all original seven criteria at the pre-cutover F3 completion stage, including actual native bridge release/marshalling, 100 rebuilt independent sessions and real Memory/TCP F2/C1/C2/G1 integration. The [completion handoff](completion-handoff.md) records that historical pre-cutover independent scoped review and complete stage evidence. Subsequent cutover removed Py4Godot and embedded CPython from `apps/mornlea-godot` in favor of pure-Rust `godot-rust` host and feature nodes in `packages/engine/crates/godot`, retaining only `app/bootstrap/{bootstrap,setup_required}.gd` as production GDScript.
