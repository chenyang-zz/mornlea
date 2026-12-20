---
doc_id: compatibility-guide
doc_revision: 2026-12-13.1
language: en
counterpart: compatibility.zh.md
---
# Compatibility and upgrades

[简体中文](compatibility.zh.md) · [LAN server](lan-server.md) · [Gameplay](gameplay.md)

`packages/audit` checks both versions of this table against source constants.

## Current version matrix

| Contract | Current version | Authoritative source constant |
|---|---|---|
| protocol | v45 | `packages/shared/network/protocol/packet.go` `ProtocolVersion` |
| engine ABI | v11 | `packages/engine/include/mornlea_engine.h` `MORNLEA_ENGINE_ABI_VERSION`; Rust `engine/src/ffi.rs` `ABI_VERSION` |
| client ABI | v19 | `packages/engine/include/mornlea_client.h` `MORNLEA_CLIENT_ABI_VERSION`; Rust `client_legacy/src/ffi.rs` `CLIENT_ABI_VERSION` |
| benchmark scenario | v23 | `packages/client/cmd/mornlea/benchmark/benchmark.go` `scenarioVersion` |

## Wire protocol

- The current protocol version is in the matrix above (defined by `ProtocolVersion` in `packages/shared/network/protocol` and re-exported as an alias by the root package `packages/shared/network`). Every mismatched version is rejected deterministically during the handshake, before Play; there is no version negotiation or downgrade decoding.
- Per-version semantics are owned by the header comment in `packages/shared/network/protocol/packet.go`; this document no longer restates each version.
- Clients only declare input intent and the server performs all authoritative resolution. `SaturationZero` is a transient hint bit that is never saved; saturation and exhaustion values are server-only quantities with no wire field. `DayPhaseOffset` is persisted only through world metadata, never in player saves.

### Historical: protocol v26–v34 per-version notes (text as of protocol v34)

- The wire protocol was v34 (defined by `ProtocolVersion` in `packages/shared/network/protocol`, re-exported by the root package `packages/shared/network`); every mismatched version was rejected during the handshake before Play, with no negotiation or downgrade decoding; earlier per-version semantics are in the header comment of `packages/shared/network/protocol/packet.go`.
- Recent versions only appended to existing packet tails or added messages; from v34 the `PassiveState` record stride changed from 37 to 38 as the one exception, other existing length limits were unchanged, and no `RejectReason` was added:
  - v26 added Play S→C ID 20 `PlaceBlockSucceeded(sequence)`, sent only to the placing session as a successful-placement acknowledgement;
  - v27 added Play C→S ID 14 `BoneMeal`, shaped like `TillSoil` (sequence + facing), with the target cell chosen by the authoritative ray;
  - v28 appended a 1-byte `Sprinting` intent bit after `Eating` at the tail of `PlayerInput`;
  - v29 appended a 1-byte `SaturationZero` hint bit after `Hunger` and before `WorldTimeTicks` in `PlayerState`;
  - v30 added Play S→C IDs 22/23/24 for night-walker messages `HostileSpawn`/`HostileState`/`HostileDespawn`: each is a `ServerTick` u64, a count u8, and up to 64 records in strictly ascending ID order (spawn carries ID/dimension/position/facing/health, state carries ID/position/velocity/facing/health, despawn carries only the ID), published per session view subscription;
  - v31 appended a 2-byte `DayPhaseOffset` display phase offset after `SaturationZero` and before `WorldTimeTicks` in `PlayerState` (u16, range `0..23999`, out-of-range values rejected by validation and codecs); the display phase is `(WorldTimeTicks + DayPhaseOffset) % 24000`, and the offset only shifts presentation without rewriting absolute time;
- v32 appended Play S→C ID 25 `CombatHit(ServerTick, Damage, TargetKind)`; the fixed 10-byte payload goes privately to the attacking player session only, never to the target, observers, trusted observers, or hostile attack targets;
- v33 appended Play S→C IDs 26/27/28 for passive cow messages `PassiveSpawn`/`PassiveState`/`PassiveDespawn`, shaped like the hostile messages and published per session view subscription;
- v34 appended a 1-byte `Grazing` flag after `Health` in the `PassiveState` record (u8, only 0/1 valid; stride 37 to 38); grazing is a transient presentation bit and is never saved;
- Clients only declared intent; `SaturationZero` was transient; `DayPhaseOffset` was persisted only through world metadata v3, never in player saves.

## Engine and client ABI

- The numerical engine ABI version is in the matrix above. A Go binary and `libmornlea_engine` from the same build form one release unit that must not be mixed across versions; `packages/shared/nativeabi`, the C header, and the Rust dynamic library must be replaced together, with no legacy fallback. Per-version changes are in the comment at `ABI_VERSION` in `packages/engine/crates/engine/src/ffi.rs`.
- The graphical client ABI version is in the matrix above. `mornlea` and `libmornlea_client_legacy.dylib` from the same build form one release unit that must not be mixed across versions; the headless dedicated server does not link the client library and is unaffected by client ABI changes. The argument-free identity export `mornlea_client_abi_version()` reports only the actual library identity; it takes no expected version and performs no negotiation or client status return. Per-version changes are in the comment at `CLIENT_ABI_VERSION` in `packages/engine/crates/client_legacy/src/ffi.rs`.
- The protocol, server save layout and benchmark scenario evolve independently of both ABIs.

### Historical: engine ABI v10 and client ABI v12–v14 notes

- The engine ABI was v10; v10 fixed the worldgen request to the `MGW1` layout 3 fifteen-material contract (v9 had added batched fluid evaluation and rescan entries on the v8 mesh registry surface).
- The client ABI was v14 and the identity export reported 14; selected-main v13's 28 versioned exports and v14's 29 versioned exports returned `ABI_VERSION` on mismatch before reading semantic input or changing window, renderer, capture, or UI/cache state.
- The v14-only `mornlea_client_render_apply_world_updates` did not exist in the selected-main v13 library; a v14 bridge requiring that MRW1 symbol had to fail at link, load, or bind time against a v13 library.
- v13 introduced window composite capture (two-step capacity query, compact top-down BGRA8 output, and the Go `Window.Capture` bridge); v14 kept it along with the single-outstanding capture pump after poll and before render.
- v12 introduced the in-process WKWebView menu bridge: the `render_upload_ui_font` export and frame TLV tag 9 UI segment (layout v1–v4 codecs) were retired (`INVALID_ARGUMENT` on use), `ui_push_state` was added for downstream JSON state, and `render_drain_ui_events` kept its signature with a versioned JSON event envelope (0 bytes for an empty queue); these surfaces remained in v13 and v14.

## Rust saves

Only the Rust server writes worlds. World metadata, players, companions, hostile mobs, passive mobs, chunks and region indexes each use one layout without a format version. Layouts can change during development. Regenerate old development worlds and backups. The server provides no migration.

Readers check record identifiers, lengths, CRC-32C and field values. Write revisions order updates and retries. A region selects the highest valid committed generation across two index banks. If a chunk is corrupt, the server can recover a valid standby record and rewrite it at a higher revision. Files recover independently after an interrupted write. There is no transaction across files.

## Backup and restore

Copy the entire world after a clean shutdown and flush, or have the server create a named backup under its exclusive world lease. `.mornlea-world-backup.json` records the source directory and world seed.

For a disposable run, place the world copy and backup in separate directories under the same temporary run directory. Run `scripts/rust-server-opt-in.sh activate --world <world> --backup <backup> --run-dir <run> --rust-bin <binary>` to create or verify the backup and start the server. Add `--dry-run` to check first. Running `scripts/rust-server-opt-in.sh restore --manifest <run>/activation-manifest.json` verifies the backup identity and digest before stopping the writer, atomically exchanging directories and retaining the displaced world. The server stays stopped. Retry with the same manifest after an interruption.

## Embedded default texture pack

- The embedded default pack is a Pastelcraft subset (MIT, by XradicalD, version `Pastelcraft 1.21.11 [R21]`; source, rename mapping, and per-file hashes are in `ATTRIBUTION.md`/`PROVENANCE.json` under `packages/client/assets/packs/pastelcraft/`), replacing the earlier Pixel Perfection subset (CC BY-SA 4.0). The beef icon still uses OpenGameArt `16x16 Food` (CC0), and cow hide and head remain procedural pixels.
- Slot names (`textures/<name>.png`), the `pack.json` contract (`format=1`), the 16×16/≤64KiB whole-pack rejection semantics, and procedural fallback for missing slots are unchanged; user-directory overrides still apply per slot name.
- `openspec/specs` needed no change for the reskin: the `texture-pack-loading` behavioral contract is unchanged, and only the pixel content of the default pack changed (synchronized when the owning change's delta spec took effect and was archived).

## Benchmark report compatibility

- The current benchmark producer scenario version is in the matrix above. The fixed input remains seven remote players, zero companions, and no injected chat, in a test world without water or farming blocks. A scenario version change records a change to the measured process itself (HUD fixed upload layout and reserved-surface worst case, per-frame instance prefix bytes, HUD atlas columns, stable block and mesh registry, worldgen ABI, authoritative tick workload, and similar); performance numbers are comparable only within one scenario version. Per-version reasons are in the comment at `scenarioVersion` in `packages/client/cmd/mornlea/benchmark/benchmark.go` and in the [performance baseline](perf-baseline.md).
- Reports from older scenario versions remain readable for same-version comparison. Cross-scenario comparison accepts only the single explicit migration allowed by `packages/tools/perfcheck/compare.go`, currently `--allow-scenario-upgrade 22:23`; earlier migration authorizations are retired and kept only as archive evidence.
- Cross-transport comparison requires both sides to have the same scenario version and `git_commit`; otherwise it is rejected.
- Performance numbers are recorded only and do not change the exit status; report structure, source identity, real overflow, data loss, and I/O errors remain hard failures.

### Historical: scenario v22 notes

- The benchmark producer was scenario v22 (from v22 the fixed world deterministically adds natural short grass above qualifying grass blocks).
- Cross-scenario comparison accepted only the explicit `--allow-scenario-upgrade 21:22`; the earlier `20:21` had retired when the producer moved to scenario v22.
